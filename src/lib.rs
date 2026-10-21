//! Platform-neutral protocol, limits, state and bounded frame storage.
pub mod cancel;
pub mod cli;
pub mod crux;
pub mod gherkin_runner;
pub mod mcp;
pub mod profile;
pub mod theme;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
    time::Instant,
};

pub const MAX_SPACES: usize = 8;
pub const MAX_REQUEST_BYTES: usize = 262_144;
pub const MAX_TEXT_BYTES: usize = 10_000;
pub const MAX_NAVIGATION_EVENTS: usize = 32;
pub const MAX_REDIRECTS: usize = 16;
pub const DEFAULT_SNAPSHOT_LIMIT: u32 = 100;
pub const MAX_SNAPSHOT_LIMIT: u32 = 500;
pub const DEFAULT_SNAPSHOT_DEPTH: u32 = 8;
pub const MAX_SNAPSHOT_DEPTH: u32 = 32;
pub const MAX_SNAPSHOT_BYTES: usize = 131_072;
pub const DEFAULT_TIMEOUT_MS: u64 = 5_000;
pub const MAX_TIMEOUT_MS: u64 = 30_000;
pub const DEFAULT_POLL_MS: u64 = 100;
pub const MAX_WAIT_CONDITIONS: usize = 8;
pub const DEFAULT_LEASE_TTL_MS: u64 = 30_000;
pub const MAX_LEASE_TTL_MS: u64 = 300_000;
pub const DEFAULT_PLAN_DEADLINE_MS: u64 = 15_000;
pub const MAX_PLAN_DEADLINE_MS: u64 = 120_000;
pub const MAX_PLAN_STEPS: usize = 64;
pub const MAX_PLAN_VARIABLES: usize = 64;
pub const MAX_PLAN_VARIABLE_BYTES: usize = 65_536;
pub const MAX_CAPTURE_SIDE: u32 = 8_192;
pub const MAX_CAPTURE_PIXELS: u64 = 16_777_216;
pub const MAX_RESOURCES: usize = 2_000;
pub const MAX_CONSOLE_MESSAGES: usize = 500;
pub const MAX_CONSOLE_MESSAGE_BYTES: usize = 2_000;
pub const MAX_CONSENT_EVENTS: usize = 32;
pub const DEFAULT_METRICS_LIMIT: u32 = 100;
pub const MAX_METRICS_LIMIT: u32 = 500;
pub const DEFAULT_RESOURCE_LIMIT: u32 = 100;
pub const MAX_RESOURCE_LIMIT: u32 = 500;
pub const MAX_RESOURCE_REDIRECTS: usize = 16;
pub const MAX_RESOURCE_URL_BYTES: usize = 4_096;
pub const MAX_RESOURCE_HEADER_BYTES: usize = 1_024;

pub fn unix_time_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// Typed command failure. `code` is stable protocol surface; `message` is for humans.
/// Plain `String` failures convert to `COMMAND_ERROR` so existing messages stay unchanged.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CommandError {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}
impl CommandError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            details: None,
        }
    }
    pub fn use_press(character: char) -> Self {
        Self::new(
            "USE_PRESS",
            format!(
                "Control character U+{:04X} cannot be inserted by type; use press",
                character as u32
            ),
        )
    }
    pub fn invalid_key(key: &str) -> Self {
        Self::new("INVALID_KEY", format!("Unknown key or chord: {key:?}"))
    }
    pub fn no_target(x: i32, y: i32) -> Self {
        Self::new(
            "NO_TARGET",
            format!("No actionable element at viewport point ({x}, {y})"),
        )
    }
    pub fn no_focus() -> Self {
        Self::new("NO_FOCUS", "No editable focused element")
    }
    pub fn probe_failed(message: impl Into<String>) -> Self {
        Self::new(
            "PROBE_FAILED",
            format!("Target/focus probe failed: {}", message.into()),
        )
    }
    pub fn invalid_argument(message: impl Into<String>) -> Self {
        Self::new("INVALID_ARGUMENT", message.into())
    }
    pub fn unsupported_condition(message: impl Into<String>) -> Self {
        Self::new("UNSUPPORTED_CONDITION", message.into())
    }
    pub fn wait_timeout(elapsed_ms: u64, timeout_ms: u64) -> Self {
        Self::new(
            "WAIT_TIMEOUT",
            format!("Wait timed out after {elapsed_ms} ms (timeout {timeout_ms} ms)"),
        )
    }
    pub fn act_timeout(elapsed_ms: u64, timeout_ms: u64) -> Self {
        Self::new(
            "ACT_TIMEOUT",
            format!("Act timed out after {elapsed_ms} ms (timeout {timeout_ms} ms)"),
        )
    }
    pub fn stale_reference(reference: &str, requested: u64, current: u64) -> Self {
        Self::new(
            "STALE_REFERENCE",
            format!(
                "Reference {reference} is stale: requested revision {requested}, current snapshot revision {current}"
            ),
        )
    }
    pub fn unsupported_action(message: impl Into<String>) -> Self {
        Self::new("UNSUPPORTED_ACTION", message.into())
    }
    pub fn invalid_target(message: impl Into<String>) -> Self {
        Self::new("INVALID_TARGET", message.into())
    }
    pub fn option_not_found(message: impl Into<String>) -> Self {
        Self::new("OPTION_NOT_FOUND", message.into())
    }
    pub fn lease_required() -> Self {
        Self::new(
            "LEASE_REQUIRED",
            "Space is claimed; provide the active lease token",
        )
    }
    pub fn lease_mismatch() -> Self {
        Self::new(
            "LEASE_MISMATCH",
            "Lease token does not match the active lease",
        )
    }
    pub fn lease_busy(owner: &str) -> Self {
        Self::new(
            "LEASE_BUSY",
            format!("Space already claimed by owner {owner:?}"),
        )
    }
    pub fn plan_timeout(elapsed_ms: u64, deadline_ms: u64) -> Self {
        Self::new(
            "PLAN_TIMEOUT",
            format!("Plan exceeded its {deadline_ms} ms deadline (elapsed {elapsed_ms} ms)"),
        )
    }
    pub fn plan_variable_missing(name: &str) -> Self {
        Self::new(
            "PLAN_VARIABLE_MISSING",
            format!("Plan variable {name:?} is not defined"),
        )
    }
    pub fn plan_variable_too_large(name: &str, bytes: usize) -> Self {
        Self::new(
            "PLAN_VARIABLE_TOO_LARGE",
            format!(
                "Plan variable {name:?} result is {bytes} bytes; max {MAX_PLAN_VARIABLE_BYTES}"
            ),
        )
    }
    pub fn capture_too_large(width: u32, height: u32) -> Self {
        Self::new(
            "CAPTURE_TOO_LARGE",
            format!(
                "Capture dimensions {width}x{height} exceed the {MAX_CAPTURE_SIDE}-px side or {MAX_CAPTURE_PIXELS}-pixel budget"
            ),
        )
    }
    pub fn invalid_capture_clip(message: impl Into<String>) -> Self {
        Self::new("INVALID_CAPTURE_CLIP", message)
    }
    pub fn capture_clip_out_of_bounds(clip: &CaptureClip, width: u32, height: u32) -> Self {
        Self::new(
            "CAPTURE_CLIP_OUT_OF_BOUNDS",
            format!(
                "Clip {}x{} at ({}, {}) does not fit in the {}x{} image",
                clip.width, clip.height, clip.x, clip.y, width, height
            ),
        )
    }
    pub fn invalid_capture_image(message: impl Into<String>) -> Self {
        Self::new("INVALID_CAPTURE_IMAGE", message)
    }
    pub fn unsupported_format(format: &str) -> Self {
        Self::new(
            "UNSUPPORTED_FORMAT",
            format!("Capture format {format:?} is not supported; use png"),
        )
    }
    pub fn invalid_emulation(message: impl Into<String>) -> Self {
        Self::new("INVALID_EMULATION", message)
    }
    pub fn unsupported_emulation(field: &str) -> Self {
        Self::new(
            "UNSUPPORTED_EMULATION",
            format!("Emulation field {field:?} is not supported by this CEF build"),
        )
    }
    pub fn invalid_consent_target(message: impl Into<String>) -> Self {
        Self::new("INVALID_CONSENT_TARGET", message)
    }
    pub fn consent_target_not_found(message: impl Into<String>) -> Self {
        Self::new("CONSENT_TARGET_NOT_FOUND", message)
    }
    pub fn consent_marketing_not_confirmed() -> Self {
        Self::new(
            "CONSENT_MARKETING_NOT_CONFIRMED",
            "accept requires acceptMarketing:true; no click was sent",
        )
    }
    pub fn invalid_metric_scope(scope: &str) -> Self {
        Self::new(
            "INVALID_METRIC_SCOPE",
            format!("metrics scope must be page, resources or all; got {scope:?}"),
        )
    }
    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }
}
impl From<String> for CommandError {
    fn from(message: String) -> Self {
        Self::new("COMMAND_ERROR", message)
    }
}
impl From<&str> for CommandError {
    fn from(message: &str) -> Self {
        Self::new("COMMAND_ERROR", message)
    }
}
impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for CommandError {}

/// CEF `cef_event_flags_t` bits. Documented here so key units do not depend on CEF.
pub const EVENTFLAG_SHIFT_DOWN: u32 = 1 << 1;
pub const EVENTFLAG_CONTROL_DOWN: u32 = 1 << 2;
pub const EVENTFLAG_ALT_DOWN: u32 = 1 << 3;
pub const EVENTFLAG_COMMAND_DOWN: u32 = 1 << 7;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct KeyModifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub meta: bool,
}
impl KeyModifiers {
    /// CEF event flags for `KeyEvent.modifiers`.
    pub fn bits(&self) -> u32 {
        let mut bits = 0;
        if self.shift {
            bits |= EVENTFLAG_SHIFT_DOWN;
        }
        if self.control {
            bits |= EVENTFLAG_CONTROL_DOWN;
        }
        if self.alt {
            bits |= EVENTFLAG_ALT_DOWN;
        }
        if self.meta {
            bits |= EVENTFLAG_COMMAND_DOWN;
        }
        bits
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamedKey {
    Enter,
    Tab,
    Escape,
    Backspace,
    Delete,
    ArrowLeft,
    ArrowUp,
    ArrowRight,
    ArrowDown,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Space,
    Function(u8),
    Character(char),
}
impl NamedKey {
    /// Windows virtual-key code (VK_*), sent with `native_key_code = 0`.
    pub fn virtual_key(&self) -> i32 {
        match self {
            Self::Enter => 0x0D,
            Self::Tab => 0x09,
            Self::Escape => 0x1B,
            Self::Backspace => 0x08,
            Self::Delete => 0x2E,
            Self::ArrowLeft => 0x25,
            Self::ArrowUp => 0x26,
            Self::ArrowRight => 0x27,
            Self::ArrowDown => 0x28,
            Self::Home => 0x24,
            Self::End => 0x23,
            Self::PageUp => 0x21,
            Self::PageDown => 0x22,
            Self::Insert => 0x2D,
            Self::Space => 0x20,
            Self::Function(n) => 0x6F + i32::from(*n),
            Self::Character(c) => c.to_ascii_uppercase() as i32 & 0xFF,
        }
    }
    /// Character that a bare press produces, before modifiers.
    pub fn character(&self) -> Option<char> {
        match self {
            Self::Enter => Some('\r'),
            Self::Space => Some(' '),
            Self::Character(c) => Some(*c),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyChord {
    pub key: NamedKey,
    pub modifiers: KeyModifiers,
}
impl KeyChord {
    /// Parse `Enter`, `Tab`, `Ctrl+A`, `Ctrl+Shift+A`, `F12`, printable `A-Z/0-9`.
    pub fn parse(input: &str) -> Result<Self, CommandError> {
        let tokens: Vec<&str> = input.split('+').collect();
        if tokens.is_empty() || tokens.iter().any(|t| t.is_empty()) {
            return Err(CommandError::invalid_key(input));
        }
        let key_token = tokens[tokens.len() - 1];
        let modifier_tokens = &tokens[..tokens.len() - 1];
        let mut modifiers = KeyModifiers::default();
        for token in modifier_tokens {
            match token.to_ascii_lowercase().as_str() {
                "shift" => modifiers.shift = true,
                "ctrl" | "control" => modifiers.control = true,
                "alt" => modifiers.alt = true,
                "meta" | "cmd" | "command" => modifiers.meta = true,
                _ => return Err(CommandError::invalid_key(input)),
            }
        }
        let key = parse_named_key(key_token).ok_or_else(|| CommandError::invalid_key(input))?;
        Ok(Self { key, modifiers })
    }
    /// Character to emit as a `CHAR` event, if this chord is text input.
    /// Control/Alt/Meta chords are shortcuts: they must not insert characters.
    pub fn text_character(&self) -> Option<char> {
        if self.modifiers.control || self.modifiers.alt || self.modifiers.meta {
            return None;
        }
        let base = self.key.character()?;
        if self.modifiers.shift {
            return Some(shifted_character(base));
        }
        Some(base)
    }
}
fn parse_named_key(token: &str) -> Option<NamedKey> {
    let lower = token.to_ascii_lowercase();
    let key = match lower.as_str() {
        "enter" | "return" => NamedKey::Enter,
        "tab" => NamedKey::Tab,
        "escape" | "esc" => NamedKey::Escape,
        "backspace" => NamedKey::Backspace,
        "delete" | "del" => NamedKey::Delete,
        "arrowleft" | "left" => NamedKey::ArrowLeft,
        "arrowup" | "up" => NamedKey::ArrowUp,
        "arrowright" | "right" => NamedKey::ArrowRight,
        "arrowdown" | "down" => NamedKey::ArrowDown,
        "home" => NamedKey::Home,
        "end" => NamedKey::End,
        "pageup" => NamedKey::PageUp,
        "pagedown" => NamedKey::PageDown,
        "insert" => NamedKey::Insert,
        "space" => NamedKey::Space,
        _ => {
            if let Some(number) = lower.strip_prefix('f')
                && let Ok(n) = number.parse::<u8>()
                && (1..=12).contains(&n)
            {
                NamedKey::Function(n)
            } else {
                let mut chars = token.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) if c.is_ascii_alphanumeric() => NamedKey::Character(c),
                    _ => return None,
                }
            }
        }
    };
    Some(key)
}
/// US-layout shifted characters for printable `A-Z/0-9` chords.
fn shifted_character(c: char) -> char {
    match c {
        '1' => '!',
        '2' => '@',
        '3' => '#',
        '4' => '$',
        '5' => '%',
        '6' => '^',
        '7' => '&',
        '8' => '*',
        '9' => '(',
        '0' => ')',
        other => other.to_ascii_uppercase(),
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SnapshotRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// One DOM-derived snapshot node. `ref` is an informational path, not an F22 actionable
/// reference. `sensitive` is internal probe metadata and is never serialized.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotNode {
    #[serde(rename = "ref")]
    pub reference: String,
    pub path: String,
    pub tag: String,
    pub role: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    pub rect: SnapshotRect,
    pub editable: bool,
    pub visible: bool,
    pub depth: u32,
    pub child_count: u32,
    #[serde(default, skip_serializing)]
    pub sensitive: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SnapshotQuery {
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default = "default_snapshot_limit")]
    pub limit: u32,
    #[serde(default = "default_snapshot_depth")]
    pub max_depth: u32,
    #[serde(default)]
    pub include_values: bool,
    #[serde(default)]
    pub cursor: u32,
}
impl Default for SnapshotQuery {
    fn default() -> Self {
        Self {
            scope: None,
            role: None,
            text: None,
            limit: DEFAULT_SNAPSHOT_LIMIT,
            max_depth: DEFAULT_SNAPSHOT_DEPTH,
            include_values: false,
            cursor: 0,
        }
    }
}
impl SnapshotQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        if !(1..=MAX_SNAPSHOT_LIMIT).contains(&self.limit) {
            return Err(CommandError::invalid_argument(format!(
                "snapshot limit must be 1..={MAX_SNAPSHOT_LIMIT}"
            )));
        }
        if !(1..=MAX_SNAPSHOT_DEPTH).contains(&self.max_depth) {
            return Err(CommandError::invalid_argument(format!(
                "snapshot maxDepth must be 1..={MAX_SNAPSHOT_DEPTH}"
            )));
        }
        for (name, value) in [
            ("scope", &self.scope),
            ("role", &self.role),
            ("text", &self.text),
        ] {
            if value.as_deref().is_some_and(|v| v.len() > 2_000) {
                return Err(CommandError::invalid_argument(format!(
                    "snapshot {name} is too long"
                )));
            }
        }
        Ok(())
    }
}

fn default_snapshot_limit() -> u32 {
    DEFAULT_SNAPSHOT_LIMIT
}
fn default_snapshot_depth() -> u32 {
    DEFAULT_SNAPSHOT_DEPTH
}
fn default_timeout_ms() -> u64 {
    DEFAULT_TIMEOUT_MS
}

fn snapshot_matches(node: &SnapshotNode, query: &SnapshotQuery) -> bool {
    if query
        .role
        .as_deref()
        .is_some_and(|role| !node.role.eq_ignore_ascii_case(role.trim()))
    {
        return false;
    }
    if let Some(text) = query
        .text
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        && !node.name.to_lowercase().contains(&text.to_lowercase())
    {
        return false;
    }
    true
}
fn snapshot_value_is_sensitive(node: &SnapshotNode) -> bool {
    if node.sensitive {
        return true;
    }
    let form_value = node.editable
        || node.value.is_some()
        || matches!(node.tag.as_str(), "input" | "textarea" | "select");
    if !form_value {
        return false;
    }
    let hint = format!("{} {} {}", node.tag, node.role, node.name).to_lowercase();
    [
        "password", "passwd", "secret", "token", "api key", "api_key", "api-key", "email",
        "e-mail", "credit", "card", "cvv", "cvc", "ssn", "one-time",
    ]
    .iter()
    .any(|needle| hint.contains(needle))
}
fn redact_snapshot_node(node: &mut SnapshotNode, include_values: bool) {
    if !include_values {
        node.value = None;
        return;
    }
    if snapshot_value_is_sensitive(node) {
        node.value = Some("[redacted]".to_string());
    }
}

/// Build one bounded snapshot page from page-derived candidate nodes. Filtering, redaction,
/// pagination and the output budget are pure host-side operations so they can be tested
/// without CEF. `scan_truncated` means the probe stopped collecting candidates early.
pub fn build_snapshot_page_with_budget(
    nodes: Vec<SnapshotNode>,
    query: &SnapshotQuery,
    scan_truncated: bool,
    budget: usize,
) -> Value {
    let filtered: Vec<SnapshotNode> = nodes
        .into_iter()
        .filter(|node| node.visible && snapshot_matches(node, query))
        .collect();
    let total = filtered.len();
    let start = (query.cursor as usize).min(total);
    let limit = query.limit.max(1) as usize;
    let mut page: Vec<SnapshotNode> = filtered.into_iter().skip(start).take(limit).collect();
    for node in &mut page {
        redact_snapshot_node(node, query.include_values);
    }
    let mut next = (start + page.len() < total).then_some((start + page.len()) as u32);
    loop {
        let value = json!({
            "derivation": "dom-js",
            "scope": query.scope,
            "count": page.len(),
            "total": total,
            "truncated": next.is_some() || scan_truncated,
            "nextCursor": next,
            "nodes": page,
        });
        let fits = serde_json::to_vec(&value)
            .map(|bytes| bytes.len() <= budget)
            .unwrap_or(false);
        if fits || page.is_empty() {
            return value;
        }
        page.pop();
        next = (start + page.len() < total).then_some((start + page.len()) as u32);
    }
}
pub fn build_snapshot_page(
    nodes: Vec<SnapshotNode>,
    query: &SnapshotQuery,
    scan_truncated: bool,
) -> Value {
    build_snapshot_page_with_budget(nodes, query, scan_truncated, MAX_SNAPSHOT_BYTES)
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum UrlMatchMode {
    #[default]
    Contains,
    Equals,
}
impl UrlMatchMode {
    pub fn matches(self, current: &str, expected: &str) -> bool {
        match self {
            Self::Contains => current.contains(expected),
            Self::Equals => current == expected,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum WaitCondition {
    Load,
    DomReady,
    Selector {
        selector: String,
    },
    Text {
        text: String,
    },
    Role {
        role: String,
        #[serde(default)]
        name: Option<String>,
    },
    Url {
        url: String,
        #[serde(default)]
        mode: UrlMatchMode,
    },
    All {
        conditions: Vec<WaitCondition>,
    },
    /// Parsed so the CLI can return a typed error instead of a generic serde failure.
    Response {
        #[serde(default)]
        url: Option<String>,
    },
    /// Parsed so the CLI can return a typed error instead of a generic serde failure.
    NetworkQuiet {
        #[serde(default)]
        idle_ms: Option<u64>,
    },
}
impl WaitCondition {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Load => "load",
            Self::DomReady => "domReady",
            Self::Selector { .. } => "selector",
            Self::Text { .. } => "text",
            Self::Role { .. } => "role",
            Self::Url { .. } => "url",
            Self::All { .. } => "all",
            Self::Response { .. } => "response",
            Self::NetworkQuiet { .. } => "networkQuiet",
        }
    }
    pub fn validate(&self) -> Result<(), CommandError> {
        self.validate_at(0)
    }
    fn validate_at(&self, depth: usize) -> Result<(), CommandError> {
        if depth > 3 {
            return Err(CommandError::invalid_argument(
                "wait condition nesting exceeds 3",
            ));
        }
        match self {
            Self::Load | Self::DomReady => Ok(()),
            Self::Selector { selector } if selector.trim().is_empty() => Err(
                CommandError::invalid_argument("selector condition requires a selector"),
            ),
            Self::Text { text } if text.trim().is_empty() => Err(CommandError::invalid_argument(
                "text condition requires text",
            )),
            Self::Role { role, .. } if role.trim().is_empty() => Err(
                CommandError::invalid_argument("role condition requires a role"),
            ),
            Self::Url { url, .. } if url.trim().is_empty() => Err(CommandError::invalid_argument(
                "url condition requires a URL fragment",
            )),
            Self::All { conditions } => {
                if conditions.is_empty() || conditions.len() > MAX_WAIT_CONDITIONS {
                    return Err(CommandError::invalid_argument(format!(
                        "all condition requires 1..={MAX_WAIT_CONDITIONS} conditions"
                    )));
                }
                for condition in conditions {
                    condition.validate_at(depth + 1)?;
                }
                Ok(())
            }
            Self::Response { .. } => Err(CommandError::unsupported_condition(
                "response conditions require F26/F28 network instrumentation",
            )),
            Self::NetworkQuiet { .. } => Err(CommandError::unsupported_condition(
                "networkQuiet requires F26/F28 network instrumentation",
            )),
            _ => Ok(()),
        }
    }
    pub fn needs_dom(&self) -> bool {
        match self {
            Self::DomReady | Self::Selector { .. } | Self::Text { .. } | Self::Role { .. } => true,
            Self::All { conditions } => conditions.iter().any(Self::needs_dom),
            _ => false,
        }
    }
    pub fn url_matches(&self, current: &str) -> bool {
        match self {
            Self::Url { url, mode } => mode.matches(current, url),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum ActAction {
    Click { x: i32, y: i32 },
    Type { text: String },
    Fill { text: String },
    Press { key: String },
    Clear,
    Navigate { url: String },
}
impl ActAction {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Click { .. } => "click",
            Self::Type { .. } => "type",
            Self::Fill { .. } => "fill",
            Self::Press { .. } => "press",
            Self::Clear => "clear",
            Self::Navigate { .. } => "navigate",
        }
    }
    pub fn validate(&self) -> Result<(), CommandError> {
        match self {
            Self::Type { text } | Self::Fill { text } => validate_text(text),
            Self::Press { key } => {
                KeyChord::parse(key)?;
                Ok(())
            }
            Self::Navigate { url } => validate_navigation_url(url),
            Self::Click { .. } | Self::Clear => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActInclude {
    #[serde(default)]
    pub snapshot: bool,
    #[serde(default)]
    pub screenshot: bool,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MouseButton {
    #[default]
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ScrollEdge {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DragPoint {
    #[serde(default)]
    pub x: Option<i32>,
    #[serde(default)]
    pub y: Option<i32>,
    #[serde(rename = "ref", default)]
    pub reference: Option<String>,
}

fn default_click_count() -> u32 {
    1
}
fn default_drag_steps() -> u32 {
    8
}

/// Refs are page-issued identifiers like `r12`; the host rejects malformed refs before
/// touching the page. Refs are page-derived and never authorization.
pub fn validate_reference(reference: &str) -> Result<(), CommandError> {
    let Some(number) = reference.strip_prefix('r') else {
        return Err(CommandError::invalid_argument(format!(
            "invalid ref {reference:?}; expected r<number>"
        )));
    };
    if number.is_empty()
        || number.len() > 12
        || number.starts_with('0')
        || !number.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(CommandError::invalid_argument(format!(
            "invalid ref {reference:?}; expected r<number>"
        )));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum PlanStep {
    Navigate {
        url: String,
        #[serde(rename = "as", default)]
        as_var: Option<String>,
    },
    Wait {
        condition: WaitCondition,
        #[serde(rename = "timeoutMs", default)]
        timeout_ms: Option<u64>,
        #[serde(rename = "pollMs", default)]
        poll_ms: Option<u64>,
        #[serde(rename = "as", default)]
        as_var: Option<String>,
    },
    Click {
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
        #[serde(rename = "as", default)]
        as_var: Option<String>,
    },
    Type {
        text: String,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        #[serde(default)]
        revision: Option<u64>,
        #[serde(rename = "as", default)]
        as_var: Option<String>,
    },
    Fill {
        text: String,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        #[serde(default)]
        revision: Option<u64>,
        #[serde(rename = "as", default)]
        as_var: Option<String>,
    },
    Clear {
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        #[serde(default)]
        revision: Option<u64>,
        #[serde(rename = "as", default)]
        as_var: Option<String>,
    },
    Press {
        key: String,
        #[serde(rename = "as", default)]
        as_var: Option<String>,
    },
    Select {
        #[serde(rename = "ref")]
        reference: String,
        #[serde(default)]
        revision: Option<u64>,
        #[serde(default)]
        value: Option<String>,
        #[serde(default)]
        label: Option<String>,
        #[serde(rename = "as", default)]
        as_var: Option<String>,
    },
    Hover {
        #[serde(default)]
        x: Option<i32>,
        #[serde(default)]
        y: Option<i32>,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        #[serde(default)]
        revision: Option<u64>,
        #[serde(rename = "as", default)]
        as_var: Option<String>,
    },
    Drag {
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
        #[serde(rename = "as", default)]
        as_var: Option<String>,
    },
    ScrollTo {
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
        #[serde(rename = "as", default)]
        as_var: Option<String>,
    },
    ScrollBy {
        #[serde(default)]
        dx: i32,
        #[serde(default)]
        dy: i32,
        #[serde(rename = "as", default)]
        as_var: Option<String>,
    },
    Snapshot {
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
        #[serde(rename = "as", default)]
        as_var: Option<String>,
    },
    Screenshot {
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
        #[serde(rename = "minGeneration", alias = "min_generation", default)]
        min_generation: Option<u64>,
        #[serde(rename = "as", default)]
        as_var: Option<String>,
    },
}
impl PlanStep {
    pub fn op_name(&self) -> &'static str {
        match self {
            Self::Navigate { .. } => "navigate",
            Self::Wait { .. } => "wait",
            Self::Click { .. } => "click",
            Self::Type { .. } => "type",
            Self::Fill { .. } => "fill",
            Self::Clear { .. } => "clear",
            Self::Press { .. } => "press",
            Self::Select { .. } => "select",
            Self::Hover { .. } => "hover",
            Self::Drag { .. } => "drag",
            Self::ScrollTo { .. } => "scrollTo",
            Self::ScrollBy { .. } => "scrollBy",
            Self::Snapshot { .. } => "snapshot",
            Self::Screenshot { .. } => "screenshot",
        }
    }
    pub fn as_var(&self) -> Option<&str> {
        match self {
            Self::Navigate { as_var, .. }
            | Self::Wait { as_var, .. }
            | Self::Click { as_var, .. }
            | Self::Type { as_var, .. }
            | Self::Fill { as_var, .. }
            | Self::Clear { as_var, .. }
            | Self::Press { as_var, .. }
            | Self::Select { as_var, .. }
            | Self::Hover { as_var, .. }
            | Self::Drag { as_var, .. }
            | Self::ScrollTo { as_var, .. }
            | Self::ScrollBy { as_var, .. }
            | Self::Snapshot { as_var, .. }
            | Self::Screenshot { as_var, .. } => as_var.as_deref(),
        }
    }
    pub fn validate(&self) -> Result<(), CommandError> {
        if let Some(name) = self.as_var() {
            validate_variable_name(name)?;
        }
        // URLs, key names and refs may be placeholders; validate them with neutral values
        // and let Engine::execute validate the interpolated command at run time.
        self.neutralized_for_validation()
            .to_command("space", None, MAX_PLAN_DEADLINE_MS)?
            .validate()
    }
    fn neutralized_for_validation(&self) -> Self {
        let reference = |value: &Option<String>| {
            value.as_ref().map(|value| {
                if value.contains("${") {
                    "r1".to_string()
                } else {
                    value.clone()
                }
            })
        };
        match self {
            Self::Navigate { url, as_var } => Self::Navigate {
                url: if url.contains("${") {
                    "http://placeholder".into()
                } else {
                    url.clone()
                },
                as_var: as_var.clone(),
            },
            Self::Click {
                x,
                y,
                reference: value,
                revision,
                button,
                click_count,
                modifiers,
                as_var,
            } => Self::Click {
                x: *x,
                y: *y,
                reference: reference(value),
                revision: *revision,
                button: *button,
                click_count: *click_count,
                modifiers: *modifiers,
                as_var: as_var.clone(),
            },
            Self::Type {
                text,
                reference: value,
                revision,
                as_var,
            } => Self::Type {
                text: text.clone(),
                reference: reference(value),
                revision: *revision,
                as_var: as_var.clone(),
            },
            Self::Fill {
                text,
                reference: value,
                revision,
                as_var,
            } => Self::Fill {
                text: text.clone(),
                reference: reference(value),
                revision: *revision,
                as_var: as_var.clone(),
            },
            Self::Clear {
                reference: value,
                revision,
                as_var,
            } => Self::Clear {
                reference: reference(value),
                revision: *revision,
                as_var: as_var.clone(),
            },
            Self::Press { key, as_var } => Self::Press {
                key: if key.contains("${") {
                    "Enter".into()
                } else {
                    key.clone()
                },
                as_var: as_var.clone(),
            },
            Self::Select {
                reference: value,
                revision,
                value: selected,
                label,
                as_var,
            } => Self::Select {
                reference: if value.contains("${") {
                    "r1".into()
                } else {
                    value.clone()
                },
                revision: *revision,
                value: selected.clone(),
                label: label.clone(),
                as_var: as_var.clone(),
            },
            Self::Hover {
                x,
                y,
                reference: value,
                revision,
                as_var,
            } => Self::Hover {
                x: *x,
                y: *y,
                reference: reference(value),
                revision: *revision,
                as_var: as_var.clone(),
            },
            Self::Drag {
                from,
                to,
                steps,
                button,
                modifiers,
                revision,
                as_var,
            } => Self::Drag {
                from: neutralize_drag(from),
                to: neutralize_drag(to),
                steps: *steps,
                button: *button,
                modifiers: *modifiers,
                revision: *revision,
                as_var: as_var.clone(),
            },
            Self::ScrollTo {
                x,
                y,
                reference: value,
                edge,
                revision,
                as_var,
            } => Self::ScrollTo {
                x: *x,
                y: *y,
                reference: reference(value),
                edge: *edge,
                revision: *revision,
                as_var: as_var.clone(),
            },
            Self::ScrollBy { dx, dy, as_var } => Self::ScrollBy {
                dx: *dx,
                dy: *dy,
                as_var: as_var.clone(),
            },
            Self::Snapshot {
                scope,
                role,
                text,
                limit,
                max_depth,
                include_values,
                cursor,
                as_var,
            } => Self::Snapshot {
                scope: scope.clone(),
                role: role.clone(),
                text: text.clone(),
                limit: *limit,
                max_depth: *max_depth,
                include_values: *include_values,
                cursor: *cursor,
                as_var: as_var.clone(),
            },
            Self::Screenshot {
                mode,
                reference: value,
                revision,
                clip,
                cursor,
                format,
                min_generation,
                as_var,
            } => Self::Screenshot {
                mode: *mode,
                reference: reference(value),
                revision: *revision,
                clip: clip.clone(),
                cursor: *cursor,
                format: format.clone(),
                min_generation: *min_generation,
                as_var: as_var.clone(),
            },
            Self::Wait {
                condition,
                timeout_ms,
                poll_ms,
                as_var,
            } => Self::Wait {
                condition: condition.clone(),
                timeout_ms: *timeout_ms,
                poll_ms: *poll_ms,
                as_var: as_var.clone(),
            },
        }
    }
    pub fn to_command(
        &self,
        space: &str,
        lease: Option<&str>,
        remaining_ms: u64,
    ) -> Result<Command, CommandError> {
        let lease = || lease.map(str::to_string);
        Ok(match self {
            Self::Navigate { url, .. } => Command::Navigate {
                space: space.to_string(),
                url: url.clone(),
                lease: lease(),
            },
            Self::Wait {
                condition,
                timeout_ms,
                poll_ms,
                ..
            } => {
                let timeout_ms = effective_wait_timeout(*timeout_ms, remaining_ms)
                    .ok_or_else(|| CommandError::plan_timeout(0, remaining_ms))?;
                Command::Wait {
                    space: space.to_string(),
                    condition: condition.clone(),
                    timeout_ms,
                    poll_ms: *poll_ms,
                }
            }
            Self::Click {
                x,
                y,
                reference,
                revision,
                button,
                click_count,
                modifiers,
                ..
            } => Command::Click {
                space: space.to_string(),
                x: *x,
                y: *y,
                reference: reference.clone(),
                revision: *revision,
                button: *button,
                click_count: *click_count,
                modifiers: *modifiers,
                lease: lease(),
            },
            Self::Type {
                text,
                reference,
                revision,
                ..
            } => Command::Type {
                space: space.to_string(),
                text: text.clone(),
                reference: reference.clone(),
                revision: *revision,
                lease: lease(),
            },
            Self::Fill {
                text,
                reference,
                revision,
                ..
            } => Command::Fill {
                space: space.to_string(),
                text: text.clone(),
                reference: reference.clone(),
                revision: *revision,
                lease: lease(),
            },
            Self::Clear {
                reference,
                revision,
                ..
            } => Command::Clear {
                space: space.to_string(),
                reference: reference.clone(),
                revision: *revision,
                lease: lease(),
            },
            Self::Press { key, .. } => Command::Press {
                space: space.to_string(),
                key: key.clone(),
                lease: lease(),
            },
            Self::Select {
                reference,
                revision,
                value,
                label,
                ..
            } => Command::Select {
                space: space.to_string(),
                reference: reference.clone(),
                revision: *revision,
                value: value.clone(),
                label: label.clone(),
                lease: lease(),
            },
            Self::Hover {
                x,
                y,
                reference,
                revision,
                ..
            } => Command::Hover {
                space: space.to_string(),
                x: *x,
                y: *y,
                reference: reference.clone(),
                revision: *revision,
                lease: lease(),
            },
            Self::Drag {
                from,
                to,
                steps,
                button,
                modifiers,
                revision,
                ..
            } => Command::Drag {
                space: space.to_string(),
                from: from.clone(),
                to: to.clone(),
                steps: *steps,
                button: *button,
                modifiers: *modifiers,
                revision: *revision,
                lease: lease(),
            },
            Self::ScrollTo {
                x,
                y,
                reference,
                edge,
                revision,
                ..
            } => Command::ScrollTo {
                space: space.to_string(),
                x: *x,
                y: *y,
                reference: reference.clone(),
                edge: *edge,
                revision: *revision,
                lease: lease(),
            },
            Self::ScrollBy { dx, dy, .. } => Command::ScrollBy {
                space: space.to_string(),
                dx: *dx,
                dy: *dy,
                lease: lease(),
            },
            Self::Snapshot {
                scope,
                role,
                text,
                limit,
                max_depth,
                include_values,
                cursor,
                ..
            } => Command::Snapshot {
                space: space.to_string(),
                scope: scope.clone(),
                role: role.clone(),
                text: text.clone(),
                limit: *limit,
                max_depth: *max_depth,
                include_values: *include_values,
                cursor: *cursor,
            },
            Self::Screenshot {
                mode,
                reference,
                revision,
                clip,
                cursor,
                format,
                min_generation,
                ..
            } => Command::Screenshot {
                space: space.to_string(),
                mode: *mode,
                reference: reference.clone(),
                revision: *revision,
                clip: clip.clone(),
                cursor: *cursor,
                format: format.clone(),
                min_generation: *min_generation,
            },
        })
    }
    pub fn interpolate(&self, variables: &BTreeMap<String, String>) -> Result<Self, CommandError> {
        let text = |value: &String| interpolate(value, variables);
        let optional = |value: &Option<String>| match value {
            Some(value) => interpolate(value, variables).map(Some),
            None => Ok(None),
        };
        Ok(match self {
            Self::Navigate { url, as_var } => Self::Navigate {
                url: text(url)?,
                as_var: as_var.clone(),
            },
            Self::Wait {
                condition,
                timeout_ms,
                poll_ms,
                as_var,
            } => Self::Wait {
                condition: interpolate_condition(condition, variables)?,
                timeout_ms: *timeout_ms,
                poll_ms: *poll_ms,
                as_var: as_var.clone(),
            },
            Self::Click {
                x,
                y,
                reference,
                revision,
                button,
                click_count,
                modifiers,
                as_var,
            } => Self::Click {
                x: *x,
                y: *y,
                reference: optional(reference)?,
                revision: *revision,
                button: *button,
                click_count: *click_count,
                modifiers: *modifiers,
                as_var: as_var.clone(),
            },
            Self::Type {
                text: value,
                reference,
                revision,
                as_var,
            } => Self::Type {
                text: text(value)?,
                reference: optional(reference)?,
                revision: *revision,
                as_var: as_var.clone(),
            },
            Self::Fill {
                text: value,
                reference,
                revision,
                as_var,
            } => Self::Fill {
                text: text(value)?,
                reference: optional(reference)?,
                revision: *revision,
                as_var: as_var.clone(),
            },
            Self::Clear {
                reference,
                revision,
                as_var,
            } => Self::Clear {
                reference: optional(reference)?,
                revision: *revision,
                as_var: as_var.clone(),
            },
            Self::Press { key, as_var } => Self::Press {
                key: text(key)?,
                as_var: as_var.clone(),
            },
            Self::Select {
                reference,
                revision,
                value,
                label,
                as_var,
            } => Self::Select {
                reference: text(reference)?,
                revision: *revision,
                value: optional(value)?,
                label: optional(label)?,
                as_var: as_var.clone(),
            },
            Self::Hover {
                x,
                y,
                reference,
                revision,
                as_var,
            } => Self::Hover {
                x: *x,
                y: *y,
                reference: optional(reference)?,
                revision: *revision,
                as_var: as_var.clone(),
            },
            Self::Drag {
                from,
                to,
                steps,
                button,
                modifiers,
                revision,
                as_var,
            } => Self::Drag {
                from: interpolate_drag(from, variables)?,
                to: interpolate_drag(to, variables)?,
                steps: *steps,
                button: *button,
                modifiers: *modifiers,
                revision: *revision,
                as_var: as_var.clone(),
            },
            Self::ScrollTo {
                x,
                y,
                reference,
                edge,
                revision,
                as_var,
            } => Self::ScrollTo {
                x: *x,
                y: *y,
                reference: optional(reference)?,
                edge: *edge,
                revision: *revision,
                as_var: as_var.clone(),
            },
            Self::ScrollBy { dx, dy, as_var } => Self::ScrollBy {
                dx: *dx,
                dy: *dy,
                as_var: as_var.clone(),
            },
            Self::Snapshot {
                scope,
                role,
                text: filter,
                limit,
                max_depth,
                include_values,
                cursor,
                as_var,
            } => Self::Snapshot {
                scope: optional(scope)?,
                role: optional(role)?,
                text: optional(filter)?,
                limit: *limit,
                max_depth: *max_depth,
                include_values: *include_values,
                cursor: *cursor,
                as_var: as_var.clone(),
            },
            Self::Screenshot {
                mode,
                reference: value,
                revision,
                clip,
                cursor,
                format,
                min_generation,
                as_var,
            } => Self::Screenshot {
                mode: *mode,
                reference: optional(value)?,
                revision: *revision,
                clip: clip.clone(),
                cursor: *cursor,
                format: format.clone(),
                min_generation: *min_generation,
                as_var: as_var.clone(),
            },
        })
    }
}

pub fn valid_variable_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}
pub fn validate_variable_name(name: &str) -> Result<(), CommandError> {
    if valid_variable_name(name) {
        Ok(())
    } else {
        Err(CommandError::invalid_argument(format!(
            "invalid plan variable name {name:?}; use [A-Za-z_][A-Za-z0-9_]*"
        )))
    }
}
pub fn interpolate(
    input: &str,
    variables: &BTreeMap<String, String>,
) -> Result<String, CommandError> {
    let mut output = String::new();
    let mut rest = input;
    while let Some(start) = rest.find("${") {
        output.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            return Err(CommandError::invalid_argument(
                "unterminated plan variable placeholder",
            ));
        };
        let name = &after[..end];
        validate_variable_name(name)?;
        let Some(value) = variables.get(name) else {
            return Err(CommandError::plan_variable_missing(name));
        };
        output.push_str(value);
        rest = &after[end + 1..];
    }
    output.push_str(rest);
    Ok(output)
}
fn interpolate_condition(
    condition: &WaitCondition,
    variables: &BTreeMap<String, String>,
) -> Result<WaitCondition, CommandError> {
    Ok(match condition {
        WaitCondition::Load => WaitCondition::Load,
        WaitCondition::DomReady => WaitCondition::DomReady,
        WaitCondition::Selector { selector } => WaitCondition::Selector {
            selector: interpolate(selector, variables)?,
        },
        WaitCondition::Text { text } => WaitCondition::Text {
            text: interpolate(text, variables)?,
        },
        WaitCondition::Role { role, name } => WaitCondition::Role {
            role: interpolate(role, variables)?,
            name: match name {
                Some(name) => Some(interpolate(name, variables)?),
                None => None,
            },
        },
        WaitCondition::Url { url, mode } => WaitCondition::Url {
            url: interpolate(url, variables)?,
            mode: *mode,
        },
        WaitCondition::All { conditions } => WaitCondition::All {
            conditions: conditions
                .iter()
                .map(|condition| interpolate_condition(condition, variables))
                .collect::<Result<Vec<_>, _>>()?,
        },
        WaitCondition::Response { url } => WaitCondition::Response {
            url: match url {
                Some(url) => Some(interpolate(url, variables)?),
                None => None,
            },
        },
        WaitCondition::NetworkQuiet { idle_ms } => {
            WaitCondition::NetworkQuiet { idle_ms: *idle_ms }
        }
    })
}
fn neutralize_drag(point: &DragPoint) -> DragPoint {
    DragPoint {
        x: point.x,
        y: point.y,
        reference: point.reference.as_ref().map(|value| {
            if value.contains("${") {
                "r1".to_string()
            } else {
                value.clone()
            }
        }),
    }
}
fn interpolate_drag(
    point: &DragPoint,
    variables: &BTreeMap<String, String>,
) -> Result<DragPoint, CommandError> {
    Ok(DragPoint {
        x: point.x,
        y: point.y,
        reference: match &point.reference {
            Some(reference) => Some(interpolate(reference, variables)?),
            None => None,
        },
    })
}
pub fn effective_wait_timeout(requested_ms: Option<u64>, remaining_ms: u64) -> Option<u64> {
    if remaining_ms == 0 {
        return None;
    }
    Some(requested_ms.unwrap_or(DEFAULT_TIMEOUT_MS).min(remaining_ms))
}
pub fn should_stop_plan(step_failed: bool, stop_on_error: bool) -> bool {
    step_failed && stop_on_error
}

static MONOTONIC_START: OnceLock<Instant> = OnceLock::new();

/// Milliseconds since the first call in this process. Resource/console timestamps use
/// this monotonic base instead of wall-clock time.
pub fn monotonic_ms() -> u64 {
    MONOTONIC_START
        .get_or_init(Instant::now)
        .elapsed()
        .as_millis() as u64
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ResourceRecord {
    pub id: u64,
    pub url: String,
    pub method: String,
    pub resource_type: String,
    pub mime: Option<String>,
    pub status: Option<i32>,
    pub error: Option<String>,
    pub initiator: Option<String>,
    pub started_at_ms: u64,
    pub duration_ms: Option<u64>,
    pub received_bytes: Option<i64>,
    pub cache_control: Option<String>,
    pub expires: Option<String>,
    pub age: Option<String>,
    pub redirects: Vec<String>,
    pub main_frame: Option<bool>,
    pub is_navigation: bool,
    pub completed: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ResourceQuery {
    pub since: Option<u64>,
    pub cursor: u32,
    pub limit: u32,
    pub resource_type: Option<String>,
    pub status: Option<i32>,
    pub url_contains: Option<String>,
    pub summary_only: bool,
}

/// Optional HTTP metadata reported for a resource response.
#[derive(Debug, Default)]
pub struct ResourceResponse {
    pub status: Option<i32>,
    pub mime: Option<String>,
    pub cache_control: Option<String>,
    pub expires: Option<String>,
    pub age: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ResourceBuffer {
    records: Vec<ResourceRecord>,
    dropped: u64,
}
impl ResourceBuffer {
    pub fn records(&self) -> &[ResourceRecord] {
        &self.records
    }
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
    pub fn start(&mut self, mut record: ResourceRecord) {
        record.url = truncate_text(&redact_url(&record.url), MAX_RESOURCE_URL_BYTES);
        record.initiator = record
            .initiator
            .as_deref()
            .map(|url| truncate_text(&redact_url(url), MAX_RESOURCE_URL_BYTES));
        record.redirects = record
            .redirects
            .iter()
            .map(|url| truncate_text(&redact_url(url), MAX_RESOURCE_URL_BYTES))
            .take(MAX_RESOURCE_REDIRECTS)
            .collect();
        if let Some(existing) = self.records.iter_mut().find(|item| item.id == record.id) {
            *existing = record;
            return;
        }
        if self.records.len() >= MAX_RESOURCES {
            self.records.remove(0);
            self.dropped += 1;
        }
        self.records.push(record);
    }
    pub fn redirect(&mut self, id: u64, url: &str) {
        if let Some(record) = self.records.iter_mut().find(|item| item.id == id)
            && record.redirects.len() < MAX_RESOURCE_REDIRECTS
        {
            record
                .redirects
                .push(truncate_text(&redact_url(url), MAX_RESOURCE_URL_BYTES));
        }
    }
    pub fn response(&mut self, id: u64, meta: ResourceResponse) {
        if let Some(record) = self.records.iter_mut().find(|item| item.id == id) {
            if meta.status.is_some() {
                record.status = meta.status;
            }
            if meta.mime.is_some() {
                record.mime = meta.mime;
            }
            if let Some(value) = meta.cache_control {
                record.cache_control = Some(truncate_text(&value, MAX_RESOURCE_HEADER_BYTES));
            }
            if let Some(value) = meta.expires {
                record.expires = Some(truncate_text(&value, MAX_RESOURCE_HEADER_BYTES));
            }
            if let Some(value) = meta.age {
                record.age = Some(truncate_text(&value, MAX_RESOURCE_HEADER_BYTES));
            }
            if meta.error.is_some() {
                record.error = meta.error;
            }
        }
    }
    pub fn complete_at(
        &mut self,
        id: u64,
        now_ms: u64,
        received_bytes: Option<i64>,
        error: Option<String>,
    ) {
        let duration = self
            .records
            .iter()
            .find(|record| record.id == id)
            .map(|record| now_ms.saturating_sub(record.started_at_ms))
            .unwrap_or(0);
        self.complete(id, duration, received_bytes, error);
    }
    pub fn complete(
        &mut self,
        id: u64,
        duration_ms: u64,
        received_bytes: Option<i64>,
        error: Option<String>,
    ) {
        if let Some(record) = self.records.iter_mut().find(|item| item.id == id) {
            record.duration_ms = Some(duration_ms);
            record.received_bytes = received_bytes;
            if error.is_some() {
                record.error = error;
            }
            record.completed = true;
        }
    }
    pub fn query(&self, query: &ResourceQuery) -> Value {
        let needle = query
            .url_contains
            .as_ref()
            .map(|value| value.to_lowercase());
        let filtered: Vec<&ResourceRecord> = self
            .records
            .iter()
            .filter(|record| {
                query
                    .since
                    .is_none_or(|since| record.started_at_ms >= since)
                    && query
                        .resource_type
                        .as_deref()
                        .is_none_or(|kind| record.resource_type.eq_ignore_ascii_case(kind))
                    && query
                        .status
                        .is_none_or(|status| record.status == Some(status))
                    && needle
                        .as_deref()
                        .is_none_or(|needle| record.url.to_lowercase().contains(needle))
            })
            .collect();
        let total = filtered.len();
        let limit = query.limit.clamp(1, MAX_RESOURCE_LIMIT) as usize;
        let start = (query.cursor as usize).min(total);
        let page: Vec<ResourceRecord> = filtered
            .iter()
            .skip(start)
            .take(limit)
            .map(|record| (*record).clone())
            .collect();
        let next_cursor = (start + page.len() < total).then_some((start + page.len()) as u32);
        let unique_urls: BTreeSet<&str> =
            filtered.iter().map(|record| record.url.as_str()).collect();
        let mut by_type: BTreeMap<String, u64> = BTreeMap::new();
        let mut by_mime: BTreeMap<String, u64> = BTreeMap::new();
        let mut by_status: BTreeMap<String, u64> = BTreeMap::new();
        let mut errors = 0u64;
        let mut received_bytes = 0i64;
        let mut duration_ms = 0u64;
        let mut cache_headers = 0u64;
        for record in &filtered {
            *by_type.entry(record.resource_type.clone()).or_default() += 1;
            let mime = record.mime.as_deref().map(mime_family).unwrap_or("unknown");
            *by_mime.entry(mime.to_string()).or_default() += 1;
            let class = match record.status {
                Some(200..=299) => "2xx",
                Some(300..=399) => "3xx",
                Some(400..=499) => "4xx",
                Some(500..=599) => "5xx",
                Some(_) => "other",
                None => "unknown",
            };
            *by_status.entry(class.into()).or_default() += 1;
            if record.error.is_some() {
                errors += 1;
            }
            received_bytes += record.received_bytes.unwrap_or(0);
            duration_ms += record.duration_ms.unwrap_or(0);
            if record.cache_control.is_some() || record.expires.is_some() || record.age.is_some() {
                cache_headers += 1;
            }
        }
        let summary = json!({
            "total": total,
            "uniqueUrls": unique_urls.len(),
            "dropped": self.dropped,
            "byType": by_type,
            "byMime": by_mime,
            "byStatus": by_status,
            "errors": errors,
            "receivedBytes": received_bytes,
            "durationMs": duration_ms,
            "cacheHeaders": cache_headers
        });
        let mut response = json!({
            "count": page.len(),
            "total": total,
            "uniqueUrls": unique_urls.len(),
            "dropped": self.dropped,
            "nextCursor": next_cursor,
            "truncated": next_cursor.is_some()
        });
        if query.summary_only {
            response["summary"] = summary;
        } else {
            response["records"] = json!(page);
            response["summary"] = summary;
        }
        response
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleMessage {
    pub level: String,
    pub source: Option<String>,
    pub line: Option<i32>,
    pub message: String,
    pub timestamp_ms: u64,
    pub truncated: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ConsoleBuffer {
    records: Vec<ConsoleMessage>,
    dropped: u64,
}
impl ConsoleBuffer {
    pub fn messages(&self) -> &[ConsoleMessage] {
        &self.records
    }
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
    pub fn push(
        &mut self,
        level: &str,
        source: Option<&str>,
        line: Option<i32>,
        message: &str,
        timestamp_ms: u64,
    ) {
        let (message, truncated) = sanitize_console_message(message);
        let message = ConsoleMessage {
            level: level.to_lowercase(),
            source: source.map(|value| truncate_text(&redact_url(value), MAX_RESOURCE_URL_BYTES)),
            line,
            message,
            timestamp_ms,
            truncated,
        };
        if self.records.len() >= MAX_CONSOLE_MESSAGES {
            self.records.remove(0);
            self.dropped += 1;
        }
        self.records.push(message);
    }
    pub fn query(&self, level: Option<&str>, since: Option<u64>, limit: u32) -> Value {
        let level = level.map(str::to_lowercase);
        let filtered: Vec<&ConsoleMessage> = self
            .records
            .iter()
            .filter(|message| {
                level.as_deref().is_none_or(|level| message.level == level)
                    && since.is_none_or(|since| message.timestamp_ms >= since)
            })
            .collect();
        let total = filtered.len();
        let limit = limit.clamp(1, MAX_CONSOLE_MESSAGES as u32) as usize;
        let page: Vec<ConsoleMessage> = filtered
            .iter()
            .take(limit)
            .map(|message| (*message).clone())
            .collect();
        json!({
            "records": page,
            "count": page.len(),
            "total": total,
            "dropped": self.dropped,
            "truncated": total > page.len()
        })
    }
    pub fn clear(&mut self) -> usize {
        let count = self.records.len();
        self.records.clear();
        self.dropped = 0;
        count
    }
}

fn sensitive_query_key(key: &str) -> bool {
    let key = key.trim().to_ascii_lowercase();
    [
        "token", "key", "password", "passwd", "secret", "auth", "email", "session", "code",
        "cookie",
    ]
    .iter()
    .any(|needle| key.contains(needle))
}

/// Redact sensitive query values. The path, scheme and non-sensitive params are preserved.
pub fn redact_url(input: &str) -> String {
    let Ok(mut parsed) = url::Url::parse(input) else {
        return redact_query_fallback(input);
    };
    let pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .map(|(key, value)| {
            if sensitive_query_key(&key) {
                (key.into_owned(), "[redacted]".into())
            } else {
                (key.into_owned(), value.into_owned())
            }
        })
        .collect();
    if !pairs.is_empty() {
        parsed.set_query(None);
        {
            let mut query = parsed.query_pairs_mut();
            for (key, value) in pairs {
                query.append_pair(&key, &value);
            }
        }
    }
    if parsed.password().is_some() {
        let _ = parsed.set_password(Some("[redacted]"));
    }
    parsed.to_string()
}

fn redact_query_fallback(input: &str) -> String {
    let Some((base, query)) = input.split_once('?') else {
        return input.to_string();
    };
    let pairs: Vec<String> = query
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some((key, _)) if sensitive_query_key(key) => format!("{key}=[redacted]"),
            _ => pair.to_string(),
        })
        .collect();
    format!("{base}?{}", pairs.join("&"))
}

fn redact_bearer(input: &str) -> String {
    let mut output = String::new();
    let mut rest = input;
    loop {
        let lower = rest.to_ascii_lowercase();
        let Some(index) = lower.find("bearer ") else {
            output.push_str(rest);
            break;
        };
        output.push_str(&rest[..index]);
        output.push_str("Bearer [redacted]");
        let after = &rest[index + 7..];
        rest = after
            .find(char::is_whitespace)
            .map(|end| &after[end..])
            .unwrap_or("");
    }
    output
}

/// Redact obvious credentials in a console message without trying to be a DLP scanner.
pub fn redact_console_message(input: &str) -> String {
    let input = redact_bearer(input);
    let mut output = Vec::new();
    let mut redact_next = false;
    for token in input.split_whitespace() {
        if redact_next {
            output.push("[redacted]".to_string());
            redact_next = false;
            continue;
        }
        if let Some((key, _)) = token.split_once('=')
            && sensitive_query_key(key)
        {
            output.push(format!("{}=[redacted]", key.trim()));
            continue;
        }
        if let Some(key) = token.strip_suffix(':')
            && sensitive_query_key(key)
        {
            output.push(token.to_string());
            redact_next = true;
            continue;
        }
        if token.starts_with("http://") || token.starts_with("https://") {
            output.push(redact_url(token));
        } else {
            output.push(token.to_string());
        }
    }
    output.join(" ")
}

fn truncate_text(input: &str, max_bytes: usize) -> String {
    if input.len() <= max_bytes {
        return input.to_string();
    }
    let marker = "[truncated]";
    let budget = max_bytes.saturating_sub(marker.len());
    let mut end = budget;
    while !input.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{}", &input[..end], marker)
}

pub fn sanitize_console_message(input: &str) -> (String, bool) {
    let redacted = redact_console_message(input);
    if redacted.len() <= MAX_CONSOLE_MESSAGE_BYTES {
        return (redacted, false);
    }
    let marker = "[truncated]";
    let budget = MAX_CONSOLE_MESSAGE_BYTES.saturating_sub(marker.len());
    let mut end = budget;
    while !redacted.is_char_boundary(end) {
        end -= 1;
    }
    (format!("{}{}", &redacted[..end], marker), true)
}

pub fn mime_family(mime: &str) -> &'static str {
    let mime = mime
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if mime == "text/css" || mime == "text/x-css" {
        "stylesheet"
    } else if mime.contains("javascript") || mime == "application/ecmascript" {
        "script"
    } else if mime.starts_with("image/") {
        "image"
    } else if mime.starts_with("font/") || mime.contains("woff") {
        "font"
    } else if mime.contains("json") {
        "json"
    } else if mime == "text/html" || mime == "application/xhtml+xml" {
        "document"
    } else if mime.starts_with("video/") || mime.starts_with("audio/") || mime == "application/ogg"
    {
        "media"
    } else {
        "other"
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConsentEvent {
    pub timestamp_ms: u64,
    pub action: String,
    pub target: String,
    pub target_ref: Option<String>,
    pub target_selector: Option<String>,
    pub target_text: Option<String>,
    pub url: String,
    pub navigation_id: u64,
    pub result: String,
}

#[derive(Debug, Clone, Default)]
pub struct ConsentTimeline {
    events: Vec<ConsentEvent>,
    dropped: u64,
}
impl ConsentTimeline {
    pub fn events(&self) -> &[ConsentEvent] {
        &self.events
    }
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
    pub fn push(&mut self, event: ConsentEvent) {
        if self.events.len() >= MAX_CONSENT_EVENTS {
            self.events.remove(0);
            self.dropped += 1;
        }
        self.events.push(event);
    }
}

pub fn validate_consent(
    action: &str,
    reference: Option<&str>,
    selector: Option<&str>,
    text: Option<&str>,
    accept_marketing: bool,
) -> Result<(), CommandError> {
    let action = action.to_ascii_lowercase();
    if action == "accept" && !accept_marketing {
        return Err(CommandError::consent_marketing_not_confirmed());
    }
    if action != "reject" && action != "accept" {
        return Err(CommandError::invalid_consent_target(
            "action must be reject or accept",
        ));
    }
    let targets = [reference.is_some(), selector.is_some(), text.is_some()]
        .into_iter()
        .filter(|present| *present)
        .count();
    if targets != 1 {
        return Err(CommandError::invalid_consent_target(
            "consent requires exactly one of ref, selector or text",
        ));
    }
    if let Some(reference) = reference
        && validate_reference(reference).is_err()
    {
        return Err(CommandError::invalid_consent_target(format!(
            "invalid consent ref {reference:?}; expected r<number>"
        )));
    }
    if let Some(selector) = selector
        && selector.trim().is_empty()
    {
        return Err(CommandError::invalid_consent_target(
            "consent selector cannot be empty",
        ));
    }
    if let Some(text) = text
        && text.trim().is_empty()
    {
        return Err(CommandError::invalid_consent_target(
            "consent text cannot be empty",
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MetricScope {
    Page,
    Resources,
    #[default]
    All,
}
impl MetricScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::Resources => "resources",
            Self::All => "all",
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Metric {
    pub name: String,
    pub value: Option<Value>,
    pub unit: String,
    pub source: String,
    pub window: String,
    pub available: bool,
    pub valid: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
impl Metric {
    pub fn number(name: &str, value: Option<f64>, unit: &str, source: &str, window: &str) -> Self {
        let available = value.is_some();
        let valid = value.is_some_and(|value| value.is_finite() && value >= 0.0);
        let reason = if valid {
            None
        } else if value.is_none() {
            Some("not reported".into())
        } else {
            Some("negative or non-finite value".into())
        };
        Self {
            name: name.into(),
            value: value.filter(|_| available).map(|value| json!(value)),
            unit: unit.into(),
            source: source.into(),
            window: window.into(),
            available,
            valid,
            reason,
        }
    }
    pub fn string(name: &str, value: Option<&str>, unit: &str, source: &str, window: &str) -> Self {
        let available = value.is_some();
        let valid = value.is_some_and(|value| !value.is_empty());
        Self {
            name: name.into(),
            value: value.map(|value| json!(value)),
            unit: unit.into(),
            source: source.into(),
            window: window.into(),
            available,
            valid,
            reason: (!valid).then(|| "not reported".into()),
        }
    }
    pub fn unavailable(name: &str, unit: &str, source: &str, window: &str, reason: &str) -> Self {
        Self {
            name: name.into(),
            value: None,
            unit: unit.into(),
            source: source.into(),
            window: window.into(),
            available: false,
            valid: false,
            reason: Some(reason.into()),
        }
    }
}

pub fn unavailable_inp() -> Metric {
    Metric::unavailable("inp", "ms", "event-timing", "page", "no interaction")
}

pub fn validate_metric_scope(scope: &str) -> Result<MetricScope, CommandError> {
    match scope.to_ascii_lowercase().as_str() {
        "page" => Ok(MetricScope::Page),
        "resources" => Ok(MetricScope::Resources),
        "all" => Ok(MetricScope::All),
        _ => Err(CommandError::invalid_metric_scope(scope)),
    }
}

pub fn bound_resource_entries(entries: Vec<Value>, limit: u32) -> (Vec<Value>, usize, bool) {
    let total = entries.len();
    let limit = limit.max(1) as usize;
    let truncated = total > limit;
    (entries.into_iter().take(limit).collect(), total, truncated)
}

pub const EMULATION_FIELDS: [&str; 7] = [
    "dpr",
    "userAgent",
    "acceptLanguage",
    "timezone",
    "colorScheme",
    "reducedMotion",
    "touch",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EmulationState {
    #[serde(default)]
    pub dpr: Option<f64>,
    #[serde(rename = "userAgent", default)]
    pub user_agent: Option<String>,
    #[serde(rename = "acceptLanguage", default)]
    pub accept_language: Option<String>,
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(rename = "colorScheme", default)]
    pub color_scheme: Option<String>,
    #[serde(rename = "reducedMotion", default)]
    pub reduced_motion: Option<String>,
    #[serde(default)]
    pub touch: Option<bool>,
}
impl EmulationState {
    pub fn is_empty(&self) -> bool {
        self.present_fields().is_empty()
    }
    pub fn present_fields(&self) -> Vec<&'static str> {
        let mut fields = Vec::new();
        if self.dpr.is_some() {
            fields.push("dpr");
        }
        if self.user_agent.is_some() {
            fields.push("userAgent");
        }
        if self.accept_language.is_some() {
            fields.push("acceptLanguage");
        }
        if self.timezone.is_some() {
            fields.push("timezone");
        }
        if self.color_scheme.is_some() {
            fields.push("colorScheme");
        }
        if self.reduced_motion.is_some() {
            fields.push("reducedMotion");
        }
        if self.touch.is_some() {
            fields.push("touch");
        }
        fields
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

pub fn validate_emulation_patch(patch: &EmulationState, reset: bool) -> Result<(), CommandError> {
    let fields = patch.present_fields();
    if reset && !fields.is_empty() {
        return Err(CommandError::invalid_emulation(
            "reset cannot be combined with emulation fields",
        ));
    }
    if !reset && fields.is_empty() {
        return Err(CommandError::invalid_emulation(
            "emulation requires at least one field or reset:true",
        ));
    }
    if let Some(dpr) = patch.dpr
        && (!dpr.is_finite() || !(0.5..=4.0).contains(&dpr))
    {
        return Err(CommandError::invalid_emulation(
            "dpr must be finite and in 0.5..=4.0",
        ));
    }
    if let Some(user_agent) = patch.user_agent.as_deref()
        && (user_agent.is_empty()
            || user_agent.len() > 1024
            || user_agent.chars().any(char::is_control))
    {
        return Err(CommandError::invalid_emulation(
            "userAgent must be 1..=1024 bytes without control characters",
        ));
    }
    if let Some(language) = patch.accept_language.as_deref()
        && (language.trim().is_empty() || language.len() > 200)
    {
        return Err(CommandError::invalid_emulation(
            "acceptLanguage must be 1..=200 bytes",
        ));
    }
    if let Some(timezone) = patch.timezone.as_deref()
        && (timezone.trim().is_empty() || timezone.len() > 100)
    {
        return Err(CommandError::invalid_emulation(
            "timezone must be 1..=100 bytes",
        ));
    }
    if let Some(scheme) = patch.color_scheme.as_deref()
        && scheme != "light"
        && scheme != "dark"
    {
        return Err(CommandError::invalid_emulation(
            "colorScheme must be light or dark",
        ));
    }
    if let Some(motion) = patch.reduced_motion.as_deref()
        && motion != "reduce"
        && motion != "no-preference"
    {
        return Err(CommandError::invalid_emulation(
            "reducedMotion must be reduce or no-preference",
        ));
    }
    Ok(())
}

pub fn merge_emulation(state: &mut EmulationState, patch: &EmulationState) {
    if patch.dpr.is_some() {
        state.dpr = patch.dpr;
    }
    if patch.user_agent.is_some() {
        state.user_agent = patch.user_agent.clone();
    }
    if patch.accept_language.is_some() {
        state.accept_language = patch.accept_language.clone();
    }
    if patch.timezone.is_some() {
        state.timezone = patch.timezone.clone();
    }
    if patch.color_scheme.is_some() {
        state.color_scheme = patch.color_scheme.clone();
    }
    if patch.reduced_motion.is_some() {
        state.reduced_motion = patch.reduced_motion.clone();
    }
    if patch.touch.is_some() {
        state.touch = patch.touch;
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CaptureMode {
    #[default]
    Viewport,
    FullPage,
    Element,
    Clip,
}
impl CaptureMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Viewport => "viewport",
            Self::FullPage => "fullPage",
            Self::Element => "element",
            Self::Clip => "clip",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CaptureClip {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}
impl CaptureClip {
    pub fn validate(&self) -> Result<(), CommandError> {
        if self.x < 0 || self.y < 0 {
            return Err(CommandError::invalid_capture_clip(
                "clip x and y must be >= 0",
            ));
        }
        if self.width == 0 || self.height == 0 {
            return Err(CommandError::invalid_capture_clip(
                "clip width and height must be > 0",
            ));
        }
        validate_capture_size(self.width, self.height)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}
impl CaptureImage {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, CommandError> {
        validate_capture_size(width, height)?;
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| CommandError::invalid_capture_image("image size overflow"))?;
        if rgba.len() != expected {
            return Err(CommandError::invalid_capture_image(format!(
                "expected {expected} RGBA bytes for {width}x{height}, got {}",
                rgba.len()
            )));
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    pub fn crop(&self, clip: &CaptureClip) -> Result<Self, CommandError> {
        clip.validate()?;
        let right = clip.x as i64 + clip.width as i64;
        let bottom = clip.y as i64 + clip.height as i64;
        if right > self.width as i64 || bottom > self.height as i64 {
            return Err(CommandError::capture_clip_out_of_bounds(
                clip,
                self.width,
                self.height,
            ));
        }
        let mut rgba = Vec::with_capacity(clip.width as usize * clip.height as usize * 4);
        for row in 0..clip.height {
            let start = (((clip.y as u32 + row) * self.width + clip.x as u32) * 4) as usize;
            let end = start + clip.width as usize * 4;
            rgba.extend_from_slice(&self.rgba[start..end]);
        }
        Self::new(clip.width, clip.height, rgba)
    }

    /// Composite the Nautaz agent cursor. Returns whether any pixel was painted.
    pub fn overlay_cursor(&mut self, x: i32, y: i32) -> bool {
        overlay_agent_cursor(&mut self.rgba, self.width, self.height, x, y)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureTile {
    pub x: u32,
    pub y: u32,
    pub image: CaptureImage,
}

pub fn validate_capture_size(width: u32, height: u32) -> Result<(), CommandError> {
    if width == 0
        || height == 0
        || width > MAX_CAPTURE_SIDE
        || height > MAX_CAPTURE_SIDE
        || (width as u64) * (height as u64) > MAX_CAPTURE_PIXELS
    {
        return Err(CommandError::capture_too_large(width, height));
    }
    Ok(())
}

pub fn stitch_capture(
    width: u32,
    height: u32,
    tiles: &[CaptureTile],
) -> Result<CaptureImage, CommandError> {
    if tiles.is_empty() {
        return Err(CommandError::invalid_capture_image(
            "capture stitching requires at least one tile",
        ));
    }
    validate_capture_size(width, height)?;
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    for tile in tiles {
        let right = tile.x as u64 + tile.image.width as u64;
        let bottom = tile.y as u64 + tile.image.height as u64;
        if right > width as u64 || bottom > height as u64 {
            return Err(CommandError::new(
                "CAPTURE_TILE_OUT_OF_BOUNDS",
                format!(
                    "Tile {}x{} at ({}, {}) does not fit in {}x{}",
                    tile.image.width, tile.image.height, tile.x, tile.y, width, height
                ),
            ));
        }
        for row in 0..tile.image.height {
            let source = (row * tile.image.width * 4) as usize;
            let destination = (((tile.y + row) * width + tile.x) * 4) as usize;
            let bytes = tile.image.width as usize * 4;
            rgba[destination..destination + bytes]
                .copy_from_slice(&tile.image.rgba[source..source + bytes]);
        }
    }
    CaptureImage::new(width, height, rgba)
}

const AGENT_CURSOR: [(i32, i32); 4] = [(0, 0), (0, 18), (5, 12), (13, 11)];

fn cursor_point_in_polygon(px: f32, py: f32) -> bool {
    let mut inside = false;
    let mut j = AGENT_CURSOR.len() - 1;
    for (i, (xi, yi)) in AGENT_CURSOR.iter().copied().enumerate() {
        let (xj, yj) = AGENT_CURSOR[j];
        if ((yi as f32 > py) != (yj as f32 > py))
            && (px < (xj - xi) as f32 * (py - yi as f32) / (yj - yi) as f32 + xi as f32)
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn set_capture_pixel(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    color: theme::Rgb,
) -> bool {
    if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
        return false;
    }
    let offset = ((y as u32 * width + x as u32) * 4) as usize;
    rgba[offset] = color.r;
    rgba[offset + 1] = color.g;
    rgba[offset + 2] = color.b;
    rgba[offset + 3] = 255;
    true
}

fn draw_capture_line(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    from: (i32, i32),
    to: (i32, i32),
) -> bool {
    let (mut x0, mut y0) = from;
    let (x1, y1) = to;
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut error = dx + dy;
    let mut painted = false;
    loop {
        painted |= set_capture_pixel(rgba, width, height, x0, y0, theme::SAL);
        if x0 == x1 && y0 == y1 {
            break;
        }
        let twice = 2 * error;
        if twice >= dy {
            error += dy;
            x0 += sx;
        }
        if twice <= dx {
            error += dx;
            y0 += sy;
        }
    }
    painted
}

pub fn overlay_agent_cursor(rgba: &mut [u8], width: u32, height: u32, x: i32, y: i32) -> bool {
    let min_x = AGENT_CURSOR.iter().map(|point| point.0).min().unwrap_or(0);
    let max_x = AGENT_CURSOR.iter().map(|point| point.0).max().unwrap_or(0);
    let min_y = AGENT_CURSOR.iter().map(|point| point.1).min().unwrap_or(0);
    let max_y = AGENT_CURSOR.iter().map(|point| point.1).max().unwrap_or(0);
    let start_x = (x + min_x).max(0);
    let end_x = (x + max_x).min(width as i32 - 1);
    let start_y = (y + min_y).max(0);
    let end_y = (y + max_y).min(height as i32 - 1);
    let mut painted = false;
    for py in start_y..=end_y {
        for px in start_x..=end_x {
            let local_x = px as f32 + 0.5 - x as f32;
            let local_y = py as f32 + 0.5 - y as f32;
            if cursor_point_in_polygon(local_x, local_y) {
                painted |= set_capture_pixel(rgba, width, height, px, py, theme::CANAL);
            }
        }
    }
    for index in 0..AGENT_CURSOR.len() {
        let from = AGENT_CURSOR[index];
        let to = AGENT_CURSOR[(index + 1) % AGENT_CURSOR.len()];
        painted |= draw_capture_line(
            rgba,
            width,
            height,
            (x + from.0, y + from.1),
            (x + to.0, y + to.1),
        );
    }
    painted
}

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
        text: String,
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
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "scrollBy")]
    ScrollBy {
        space: String,
        #[serde(default)]
        dx: i32,
        #[serde(default)]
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
    },
    #[serde(rename = "cancel")]
    Cancel {
        #[serde(default)]
        space: Option<String>,
        #[serde(default)]
        reason: Option<String>,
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
    #[serde(rename = "shutdown")]
    Shutdown,
}
impl Command {
    pub fn validate(&self) -> Result<(), CommandError> {
        match self {
            Self::Create { viewport } | Self::Resize { viewport, .. } => viewport.validate()?,
            Self::Navigate { url, .. } => validate_navigation_url(url)?,
            Self::Type {
                text,
                reference,
                revision,
                ..
            }
            | Self::Fill {
                text,
                reference,
                revision,
                ..
            } => {
                validate_text(text)?;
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
                ..
            } => {
                validate_point_or_ref(*x, *y, reference, *revision)?;
                if !(1..=3).contains(click_count) {
                    return Err(CommandError::invalid_argument("clickCount must be 1..=3"));
                }
            }
            Self::Hover {
                x,
                y,
                reference,
                revision,
                ..
            } => validate_point_or_ref(*x, *y, reference, *revision)?,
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
                ..
            } => {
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
                if reference.is_none() && edge.is_none() && x.is_none() && y.is_none() {
                    return Err(CommandError::invalid_argument(
                        "scrollTo requires ref, edge, x or y",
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
            Self::Snapshot {
                scope,
                role,
                text,
                limit,
                max_depth,
                include_values: _,
                cursor: _,
                ..
            } => {
                SnapshotQuery {
                    scope: scope.clone(),
                    role: role.clone(),
                    text: text.clone(),
                    limit: *limit,
                    max_depth: *max_depth,
                    include_values: false,
                    cursor: 0,
                }
                .validate()?;
            }
            Self::Wait {
                condition,
                timeout_ms,
                poll_ms,
                ..
            } => {
                validate_timeout(*timeout_ms)?;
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
                crate::crux::CruxRequest::new(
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
            Self::Emulation {
                dpr,
                user_agent,
                accept_language,
                timezone,
                color_scheme,
                reduced_motion,
                touch,
                reset,
                ..
            } => validate_emulation_patch(
                &EmulationState {
                    dpr: *dpr,
                    user_agent: user_agent.clone(),
                    accept_language: accept_language.clone(),
                    timezone: timezone.clone(),
                    color_scheme: color_scheme.clone(),
                    reduced_motion: reduced_motion.clone(),
                    touch: *touch,
                },
                *reset,
            )?,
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
            Self::Console { level, limit, .. } => {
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
            Self::Assets { .. } => {}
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
                ..
            } => {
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
            Self::Scroll { delta_y, .. } if delta_y.unsigned_abs() > 10000 => {
                return Err("Scroll exceeds limit".into());
            }
            _ => {}
        }
        Ok(())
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
                | Self::Metrics { .. }
                | Self::Resources { .. }
                | Self::Console { .. }
                | Self::Assets { .. }
                | Self::Snapshot { .. }
                | Self::Wait { .. }
                | Self::Claim { .. }
                | Self::Release { .. }
                | Self::Shutdown
        )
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
            | Self::Select { lease, .. }
            | Self::ScrollTo { lease, .. }
            | Self::ScrollBy { lease, .. }
            | Self::Back { lease, .. }
            | Self::Forward { lease, .. }
            | Self::Reload { lease, .. }
            | Self::Consent { lease, .. }
            | Self::Emulation { lease, .. }
            | Self::Scroll { lease, .. }
            | Self::Plan { lease, .. }
            | Self::Act { lease, .. } => lease.as_deref(),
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
fn default_capture_format() -> String {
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
fn validate_point_or_ref(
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
fn validate_drag_point(point: &DragPoint) -> Result<(), CommandError> {
    validate_point_or_ref(point.x, point.y, &point.reference, None)
}
fn validate_timeout(timeout_ms: u64) -> Result<(), CommandError> {
    if !(1..=MAX_TIMEOUT_MS).contains(&timeout_ms) {
        return Err(CommandError::invalid_argument(format!(
            "timeoutMs must be 1..={MAX_TIMEOUT_MS}"
        )));
    }
    Ok(())
}
fn validate_navigation_url(url: &str) -> Result<(), CommandError> {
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
fn validate_text(text: &str) -> Result<(), CommandError> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(format!("Text exceeds {MAX_TEXT_BYTES} bytes").into());
    }
    if let Some(character) = text.chars().find(|c| c.is_ascii_control()) {
        return Err(CommandError::use_press(character));
    }
    Ok(())
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub id: String,
    #[serde(flatten)]
    pub command: Command,
}
#[derive(Debug, Serialize)]
pub struct Response {
    pub id: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Value>,
    pub duration_ms: f64,
}
pub fn respond(
    id: String,
    start: Instant,
    result: Result<Value, impl Into<CommandError>>,
) -> Response {
    let duration_ms = start.elapsed().as_secs_f64() * 1000.;
    match result {
        Ok(v) => Response {
            id,
            ok: true,
            result: Some(v),
            error: None,
            duration_ms,
        },
        Err(e) => {
            let e: CommandError = e.into();
            Response {
                id,
                ok: false,
                result: None,
                error: Some({
                    let mut error = json!({"code":e.code,"message":e.message});
                    if let Some(details) = e.details {
                        if let Some(details) = details.as_object() {
                            for (key, value) in details {
                                error[key] = value.clone();
                            }
                        } else {
                            error["details"] = details;
                        }
                    }
                    error
                }),
                duration_ms,
            }
        }
    }
}
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    Created,
    Loading,
    Loaded,
    Failed,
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
    pub navigation_id: u64,
    #[serde(rename = "type")]
    pub event_type: NavigationEventType,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
struct Lease {
    token: String,
    owner: String,
    expires_at_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceState {
    pub id: String,
    pub viewport: Viewport,
    pub phase: Phase,
    /// URL last observed from CEF (address change / load end), not merely the request.
    pub url: String,
    pub error: Option<String>,
    pub cursor: Option<(i32, i32)>,
    #[serde(skip)]
    pub resources: ResourceBuffer,
    #[serde(skip)]
    pub console: ConsoleBuffer,
    #[serde(default)]
    pub emulation: EmulationState,
    #[serde(skip)]
    pub consent: ConsentTimeline,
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
    #[serde(skip)]
    navigation_requested: bool,
    /// A top-level navigation currently owns `navigation_id`.
    #[serde(skip)]
    navigation_active: bool,
    /// A commit event was already appended for the current navigation.
    #[serde(skip)]
    commit_recorded: bool,
    #[serde(skip)]
    failed_navigation_id: Option<u64>,
    /// Redirects observed before `on_load_start` allocates the new navigation.
    #[serde(skip)]
    pending_redirects: Vec<String>,
    #[serde(skip)]
    snapshot_revision: u64,
    #[serde(skip)]
    snapshot_navigation_id: u64,
    #[serde(skip)]
    snapshot_known: bool,
    #[serde(skip)]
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
            resources: ResourceBuffer::default(),
            console: ConsoleBuffer::default(),
            emulation: EmulationState::default(),
            consent: ConsentTimeline::default(),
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
        let mut v = serde_json::to_value(self).expect("SpaceState serializes");
        v["frameGeneration"] = json!(frame_generation);
        let (owner, expires) = self.lease_status(now_ms);
        v["leaseOwner"] = json!(owner);
        v["leaseExpiresAt"] = json!(expires);
        v["consentEvents"] = json!(self.consent.events());
        v["consentEventsDropped"] = json!(self.consent.dropped());
        v
    }
    pub fn lease_status(&self, now_ms: u64) -> (Option<&str>, Option<u64>) {
        match &self.lease {
            Some(lease) if lease.expires_at_ms > now_ms => {
                (Some(lease.owner.as_str()), Some(lease.expires_at_ms))
            }
            _ => (None, None),
        }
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
    pub fn point(&self, x: i32, y: i32) -> Result<(), String> {
        if x < 0 || y < 0 || x as u32 >= self.viewport.width || y as u32 >= self.viewport.height {
            Err("Point outside viewport".into())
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
        self.navigation_requested = true;
        self.redirects.clear();
        self.pending_redirects.clear();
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
            navigation_id: self.navigation_id,
            event_type,
            url,
            title,
            error,
        });
    }
}
#[derive(Default)]
pub struct Registry {
    pub spaces: BTreeMap<String, SpaceState>,
}
impl Registry {
    pub fn create(&mut self, viewport: Viewport) -> Result<SpaceState, String> {
        viewport.validate()?;
        if self.spaces.len() >= MAX_SPACES {
            return Err("Space limit reached".into());
        }
        let s = SpaceState::new(viewport);
        self.spaces.insert(s.id.clone(), s.clone());
        Ok(s)
    }
    pub fn close(&mut self, id: &str) -> Result<SpaceState, String> {
        self.spaces.remove(id).ok_or_else(|| "Unknown space".into())
    }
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
    /// Gate a capture on the freshness protocol (see `SpaceState::to_json`).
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
        for px in b.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        b
    }
}
/// Validate the JSON object emitted by the in-page probe. The probe is page-derived data:
/// it is untrusted, but a malformed shape is a probe failure rather than silent success.
fn validate_probe_node(node: &Value) -> Result<(), CommandError> {
    if !node.is_object() {
        return Err(CommandError::probe_failed("target/focus is not an object"));
    }
    for key in ["tag", "role", "name", "ref"] {
        if !node.get(key).is_some_and(Value::is_string) {
            return Err(CommandError::probe_failed(format!(
                "target/focus missing string field {key}"
            )));
        }
    }
    let rect = node
        .get("rect")
        .ok_or_else(|| CommandError::probe_failed("target/focus missing rect"))?;
    if !rect.is_object()
        || !["x", "y", "width", "height"]
            .iter()
            .all(|key| rect.get(*key).is_some_and(Value::is_number))
    {
        return Err(CommandError::probe_failed(
            "target/focus rect must contain numeric x/y/width/height",
        ));
    }
    Ok(())
}
fn probe_error(value: &Value) -> Option<CommandError> {
    value.get("error").map(|error| {
        CommandError::probe_failed(error.as_str().unwrap_or("malformed error payload"))
    })
}
pub fn parse_focus_probe(value: &Value) -> Result<Option<Value>, CommandError> {
    if let Some(error) = probe_error(value) {
        return Err(error);
    }
    let focus = value
        .get("focus")
        .ok_or_else(|| CommandError::probe_failed("missing focus field"))?;
    if focus.is_null() {
        return Ok(None);
    }
    validate_probe_node(focus)?;
    Ok(Some(focus.clone()))
}
pub fn parse_click_probe(value: &Value) -> Result<(Option<Value>, Option<Value>), CommandError> {
    if let Some(error) = probe_error(value) {
        return Err(error);
    }
    let target = value
        .get("target")
        .ok_or_else(|| CommandError::probe_failed("missing target field"))?;
    let focus = value
        .get("focus")
        .ok_or_else(|| CommandError::probe_failed("missing focus field"))?;
    let target = if target.is_null() {
        None
    } else {
        validate_probe_node(target)?;
        Some(target.clone())
    };
    let focus = if focus.is_null() {
        None
    } else {
        validate_probe_node(focus)?;
        Some(focus.clone())
    };
    Ok((target, focus))
}
/// Diagnostic backend does NOT pretend to render a browser.
pub fn diagnostic(command: Command) -> Result<Value, CommandError> {
    command.validate()?;
    match command {
        Command::Capabilities => Ok(
            json!({"product":"Nautaz Browser","cli":"nautaz","engine":"none","build":"protocol-only","browserAvailable":false,"requiredFeature":"cef-engine"}),
        ),
        Command::Crux {
            url,
            origin,
            form_factor,
            metrics,
            allow_internal,
        } => crate::crux::execute(url, origin, &form_factor, metrics, allow_internal),
        _ => Err("ENGINE_UNAVAILABLE: build with --features cef-engine (or desktop)".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_url_and_viewport() {
        for u in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://a:b@host/",
        ] {
            assert!(
                Command::Navigate {
                    space: "x".into(),
                    url: u.into(),
                    lease: None
                }
                .validate()
                .is_err()
            );
        }
        assert!(
            Viewport {
                width: 0,
                height: 800
            }
            .validate()
            .is_err()
        );
        assert!(
            Command::Navigate {
                space: "x".into(),
                url: "http://localhost:3000".into(),
                lease: None
            }
            .validate()
            .is_ok()
        );
    }
    #[test]
    fn bounds_spaces_and_preserves_identity() {
        let mut r = Registry::default();
        let a = r.create(Viewport::default()).unwrap();
        for _ in 1..MAX_SPACES {
            r.create(Viewport::default()).unwrap();
        }
        assert!(r.create(Viewport::default()).is_err());
        r.close(&a.id).unwrap();
        assert!(r.close(&a.id).is_err());
        assert!(r.create(Viewport::default()).is_ok());
    }
    #[test]
    fn frame_replaces_and_converts_bgra() {
        let mut f = Frame::default();
        f.replace(1, 1, &[1, 2, 3, 255]).unwrap();
        assert_eq!(f.rgba(), [3, 2, 1, 255]);
        f.replace(1, 1, &[4, 5, 6, 255]).unwrap();
        assert_eq!(f.bgra.len(), 4);
        assert_eq!(f.generation, 2);
        assert!(f.replace(3841, 1, &[]).is_err());
        assert!(f.replace(1, 1, &[1, 2, 3]).is_err());
    }
    #[test]
    fn navigation_resets_error_and_cursor() {
        let mut s = SpaceState::new(Viewport::default());
        s.error = Some("old".into());
        s.cursor = Some((1, 1));
        s.begin_navigation("https://example.com".into());
        assert_eq!(s.phase, Phase::Loading);
        assert!(s.error.is_none());
        assert!(s.cursor.is_none());
        assert!(s.point(1280, 0).is_err());
    }
    #[test]
    fn protocol_and_honest_unavailable_backend() {
        let r:Request=serde_json::from_str(r#"{"id":"1","method":"space.create","params":{"viewport":{"width":800,"height":600}}}"#).unwrap();
        assert!(diagnostic(r.command).is_err());
        assert_eq!(
            diagnostic(Command::Capabilities).unwrap()["browserAvailable"],
            false
        );
        assert!(
            serde_json::from_str::<Request>(r#"{"id":"1","method":"eval","params":{}}"#).is_err()
        );
    }
    #[test]
    fn screenshot_min_generation_is_optional() {
        let r: Request =
            serde_json::from_str(r#"{"id":"1","method":"screenshot","params":{"space":"s"}}"#)
                .unwrap();
        assert!(matches!(
            r.command,
            Command::Screenshot {
                min_generation: None,
                ..
            }
        ));
        let r: Request = serde_json::from_str(
            r#"{"id":"1","method":"screenshot","params":{"space":"s","min_generation":7}}"#,
        )
        .unwrap();
        assert!(matches!(
            r.command,
            Command::Screenshot {
                min_generation: Some(7),
                ..
            }
        ));
    }
    #[test]
    fn frame_requires_minimum_generation() {
        let mut f = Frame::default();
        // No frame yet: even an unconstrained capture has nothing to return.
        assert!(
            f.require_generation(None)
                .unwrap_err()
                .starts_with("NO_FRAME")
        );
        f.replace(1, 1, &[0, 0, 0, 255]).unwrap();
        f.replace(1, 1, &[0, 0, 0, 255]).unwrap();
        assert!(f.require_generation(None).is_ok());
        assert!(f.require_generation(Some(2)).is_ok());
        let e = f.require_generation(Some(3)).unwrap_err();
        assert_eq!(e, "STALE_FRAME: frame generation 2 < required 3");
    }
    #[test]
    fn status_json_reports_frame_generation() {
        let s = SpaceState::new(Viewport::default());
        let v = s.to_json(0);
        assert_eq!(v["frameGeneration"], 0);
        assert_eq!(v["phase"], "created");
        assert_eq!(s.to_json(42)["frameGeneration"], 42);
        assert_eq!(v["id"], s.id);
    }

    fn command(json: &str) -> Request {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn f23_type_rejects_ascii_controls_with_use_press() {
        for control in ["\r", "\t", "\n", "\u{0}", "\u{1}", "\u{1b}", "\u{7f}"] {
            let command = Command::Type {
                space: "s".into(),
                text: format!("a{control}b"),
                reference: None,
                revision: None,
                lease: None,
            };
            let error = command.validate().unwrap_err();
            assert_eq!(error.code, "USE_PRESS", "control {control:?}");
        }
        for printable in ["hola", "español", "line one", "emoji 🙂"] {
            Command::Type {
                space: "s".into(),
                text: printable.into(),
                reference: None,
                revision: None,
                lease: None,
            }
            .validate()
            .unwrap();
        }
    }

    #[test]
    fn f23_press_parses_named_keys_and_chords() {
        let enter = KeyChord::parse("Enter").unwrap();
        assert_eq!(enter.key, NamedKey::Enter);
        assert_eq!(enter.modifiers, KeyModifiers::default());
        assert_eq!(enter.key.virtual_key(), 0x0D);

        let select_all = KeyChord::parse("Ctrl+A").unwrap();
        assert_eq!(select_all.key, NamedKey::Character('A'));
        assert!(select_all.modifiers.control);
        assert!(!select_all.modifiers.shift);
        assert_eq!(select_all.key.virtual_key(), 0x41);

        let back_tab = KeyChord::parse("Shift+Tab").unwrap();
        assert_eq!(back_tab.key, NamedKey::Tab);
        assert!(back_tab.modifiers.shift);
        assert_eq!(back_tab.key.virtual_key(), 0x09);

        let chord = KeyChord::parse("Ctrl+Shift+A").unwrap();
        assert!(chord.modifiers.control && chord.modifiers.shift);

        for (name, key) in [
            ("Return", NamedKey::Enter),
            ("Esc", NamedKey::Escape),
            ("Backspace", NamedKey::Backspace),
            ("Del", NamedKey::Delete),
            ("Left", NamedKey::ArrowLeft),
            ("Up", NamedKey::ArrowUp),
            ("Right", NamedKey::ArrowRight),
            ("Down", NamedKey::ArrowDown),
            ("Home", NamedKey::Home),
            ("End", NamedKey::End),
            ("PageUp", NamedKey::PageUp),
            ("PageDown", NamedKey::PageDown),
            ("Insert", NamedKey::Insert),
            ("Space", NamedKey::Space),
            ("F1", NamedKey::Function(1)),
            ("F12", NamedKey::Function(12)),
            ("0", NamedKey::Character('0')),
            ("z", NamedKey::Character('z')),
        ] {
            assert_eq!(KeyChord::parse(name).unwrap().key, key, "{name}");
        }
        assert!(KeyChord::parse("Meta+A").unwrap().modifiers.meta);
        assert!(KeyChord::parse("Cmd+A").unwrap().modifiers.meta);
        assert_eq!(
            KeyChord::parse("Control+Alt+Delete").unwrap().key,
            NamedKey::Delete
        );

        for invalid in [
            "", "Banana", "F13", "Ctrl+", "Ctrl++", "+A", "AB", "Hyper+A", "Ctrl+ ",
        ] {
            let error = KeyChord::parse(invalid).unwrap_err();
            assert_eq!(error.code, "INVALID_KEY", "{invalid:?}");
        }
        let error = Command::Press {
            space: "s".into(),
            key: "Banana".into(),
            lease: None,
        }
        .validate()
        .unwrap_err();
        assert_eq!(error.code, "INVALID_KEY");
    }

    #[test]
    fn press_sends_expected_virtual_keys_and_characters() {
        assert_eq!(NamedKey::Enter.virtual_key(), 0x0D);
        assert_eq!(NamedKey::Tab.virtual_key(), 0x09);
        assert_eq!(NamedKey::Escape.virtual_key(), 0x1B);
        assert_eq!(NamedKey::Backspace.virtual_key(), 0x08);
        assert_eq!(NamedKey::Delete.virtual_key(), 0x2E);
        assert_eq!(NamedKey::ArrowLeft.virtual_key(), 0x25);
        assert_eq!(NamedKey::ArrowUp.virtual_key(), 0x26);
        assert_eq!(NamedKey::ArrowRight.virtual_key(), 0x27);
        assert_eq!(NamedKey::ArrowDown.virtual_key(), 0x28);
        assert_eq!(NamedKey::Home.virtual_key(), 0x24);
        assert_eq!(NamedKey::End.virtual_key(), 0x23);
        assert_eq!(NamedKey::PageUp.virtual_key(), 0x21);
        assert_eq!(NamedKey::PageDown.virtual_key(), 0x22);
        assert_eq!(NamedKey::Insert.virtual_key(), 0x2D);
        assert_eq!(NamedKey::Space.virtual_key(), 0x20);
        assert_eq!(NamedKey::Function(12).virtual_key(), 0x7B);
        assert_eq!(NamedKey::Character('a').virtual_key(), 0x41);
        assert_eq!(NamedKey::Character('7').virtual_key(), 0x37);
        assert_eq!(NamedKey::Enter.character(), Some('\r'));
        assert_eq!(NamedKey::Space.character(), Some(' '));
        assert_eq!(NamedKey::Character('a').character(), Some('a'));
        assert_eq!(NamedKey::Tab.character(), None);
        assert_eq!(
            KeyChord::parse("Shift+A").unwrap().text_character(),
            Some('A')
        );
        // Control chords are shortcuts, not text: never emit a CHAR event for them.
        assert_eq!(KeyChord::parse("Ctrl+A").unwrap().text_character(), None);
    }

    #[test]
    fn f23_fill_and_clear_serde_and_validation() {
        let fill = command(r#"{"id":"1","method":"fill","params":{"space":"s","text":"hola"}}"#);
        assert!(
            matches!(&fill.command, Command::Fill { space, text, .. } if space == "s" && text == "hola")
        );
        fill.command.validate().unwrap();

        let clear = command(r#"{"id":"1","method":"clear","params":{"space":"s"}}"#);
        assert!(matches!(&clear.command, Command::Clear { space, .. } if space == "s"));
        clear.command.validate().unwrap();

        let with_control =
            command(r#"{"id":"1","method":"fill","params":{"space":"s","text":"a\tb"}}"#);
        assert_eq!(
            with_control.command.validate().unwrap_err().code,
            "USE_PRESS"
        );

        let limit = "a".repeat(10_000);
        Command::Fill {
            space: "s".into(),
            text: limit,
            reference: None,
            revision: None,
            lease: None,
        }
        .validate()
        .unwrap();
        let error = Command::Fill {
            space: "s".into(),
            text: format!("{}b", "a".repeat(10_000)),
            reference: None,
            revision: None,
            lease: None,
        }
        .validate()
        .unwrap_err();
        assert_eq!(error.code, "COMMAND_ERROR");
        assert_eq!(error.message, "Text exceeds 10000 bytes");
        assert_eq!(
            Command::Type {
                space: "s".into(),
                text: "a".repeat(10_001),
                reference: None,
                revision: None,
                lease: None,
            }
            .validate()
            .unwrap_err()
            .message,
            "Text exceeds 10000 bytes"
        );

        assert!(
            serde_json::from_str::<Request>(
                r#"{"id":"1","method":"clear","params":{"space":"s","text":"x"}}"#
            )
            .is_err()
        );
    }

    #[test]
    fn respond_serializes_typed_error_codes_and_keeps_command_error() {
        let start = Instant::now();
        let typed = serde_json::to_value(respond(
            "1".into(),
            start,
            Err(CommandError::new("USE_PRESS", "control character")),
        ))
        .unwrap();
        assert_eq!(typed["ok"], false);
        assert_eq!(typed["error"]["code"], "USE_PRESS");
        assert_eq!(typed["error"]["message"], "control character");

        let legacy =
            serde_json::to_value(respond("2".into(), start, Err("boom".to_string()))).unwrap();
        assert_eq!(legacy["ok"], false);
        assert_eq!(legacy["error"]["code"], "COMMAND_ERROR");
        assert_eq!(legacy["error"]["message"], "boom");
    }

    #[test]
    fn f50_command_navigation_allocates_one_id_and_records_events() {
        let mut s = SpaceState::new(Viewport::default());
        s.begin_navigation("http://example.test/one".into());
        // The command records intent; the CEF callback owns the allocation.
        assert_eq!(s.navigation_id, 0);
        assert_eq!(s.requested_url, "http://example.test/one");
        assert_eq!(s.phase, Phase::Loading);

        s.mark_navigation_requested();
        s.observe_navigation_start("http://example.test/one");
        assert_eq!(s.navigation_id, 1);
        // A repeated start callback for the same navigation must not increment.
        s.observe_navigation_start("http://example.test/one");
        assert_eq!(s.navigation_id, 1);

        s.observe_address_change("http://example.test/one");
        s.observe_title("One");
        s.observe_load_end("http://example.test/one");

        assert_eq!(s.url, "http://example.test/one");
        assert_eq!(s.title, "One");
        assert_eq!(s.phase, Phase::Loaded);
        assert_eq!(
            s.navigation_events
                .iter()
                .map(|e| e.event_type)
                .collect::<Vec<_>>(),
            vec![
                NavigationEventType::Start,
                NavigationEventType::Commit,
                NavigationEventType::Finish
            ]
        );
        assert!(s.navigation_events.iter().all(|e| e.navigation_id == 1));
        assert_eq!(
            s.navigation_events.last().unwrap().title.as_deref(),
            Some("One")
        );
        assert_eq!(s.requested_url, "http://example.test/one");
    }

    #[test]
    fn f50_loading_state_and_load_start_never_double_increment() {
        // Order A: loading-state callback arrives before on_load_start.
        let mut a = SpaceState::new(Viewport::default());
        a.begin_navigation("http://example.test/a".into());
        a.observe_loading_state(true, false, false);
        assert_eq!(a.navigation_id, 0);
        a.observe_navigation_start("http://example.test/a");
        assert_eq!(a.navigation_id, 1);
        a.observe_loading_state(true, false, false);
        assert_eq!(a.navigation_id, 1);
        a.observe_loading_state(false, false, false);
        assert_eq!(a.phase, Phase::Loaded);
        assert_eq!(
            a.navigation_events.last().unwrap().event_type,
            NavigationEventType::Finish
        );

        // Order B: on_load_start arrives first.
        let mut b = SpaceState::new(Viewport::default());
        b.begin_navigation("http://example.test/b".into());
        b.observe_navigation_start("http://example.test/b");
        assert_eq!(b.navigation_id, 1);
        b.observe_loading_state(true, false, false);
        assert_eq!(b.navigation_id, 1);

        // A new user navigation while the previous one is still active gets a new id.
        b.mark_navigation_requested();
        b.observe_navigation_start("http://example.test/c");
        assert_eq!(b.navigation_id, 2);
    }

    #[test]
    fn f50_click_and_same_document_navigation_increment_ids() {
        let mut s = SpaceState::new(Viewport::default());
        s.observe_navigation_start("http://example.test/one");
        s.observe_address_change("http://example.test/one");
        s.observe_title("One");
        s.observe_load_end("http://example.test/one");
        assert_eq!(s.navigation_id, 1);
        assert_eq!(s.phase, Phase::Loaded);

        // Click/link navigation: requestedUrl is not rewritten by a click.
        s.mark_navigation_requested();
        s.observe_navigation_start("http://example.test/two");
        assert_eq!(s.navigation_id, 2);
        s.observe_address_change("http://example.test/two");
        s.observe_title("Two");
        s.observe_load_end("http://example.test/two");
        assert_eq!(s.url, "http://example.test/two");
        assert_eq!(s.requested_url, "");

        // Same-document navigation (fragment/history): no load callbacks, still one id.
        let before = s.navigation_id;
        s.observe_address_change("http://example.test/two#section");
        assert_eq!(s.navigation_id, before + 1);
        assert_eq!(s.url, "http://example.test/two#section");
        assert_eq!(s.phase, Phase::Loaded);
        let last_three = &s.navigation_events[s.navigation_events.len() - 3..];
        assert_eq!(
            last_three.iter().map(|e| e.event_type).collect::<Vec<_>>(),
            vec![
                NavigationEventType::Start,
                NavigationEventType::Commit,
                NavigationEventType::Finish
            ]
        );
        assert!(last_three.iter().all(|e| e.navigation_id == before + 1));
    }

    #[test]
    fn f50_back_forward_reload_serde_and_can_flags() {
        let back = command(r#"{"id":"1","method":"back","params":{"space":"s"}}"#);
        assert!(matches!(&back.command, Command::Back { space, .. } if space == "s"));
        let forward = command(r#"{"id":"1","method":"forward","params":{"space":"s"}}"#);
        assert!(matches!(&forward.command, Command::Forward { space, .. } if space == "s"));
        let reload = command(r#"{"id":"1","method":"reload","params":{"space":"s"}}"#);
        assert!(matches!(&reload.command, Command::Reload { space, .. } if space == "s"));

        let mut s = SpaceState::new(Viewport::default());
        s.observe_loading_state(true, false, false);
        assert_eq!(s.navigation_id, 0);
        s.observe_navigation_start("http://example.test/one");
        assert_eq!(s.navigation_id, 1);
        s.observe_loading_state(false, true, false);
        assert!(s.can_go_back);
        assert!(!s.can_go_forward);

        // Back/forward/reload also arrive through loading state + on_load_start.
        s.observe_loading_state(true, true, true);
        assert_eq!(s.navigation_id, 1);
        s.observe_navigation_start("http://example.test/two");
        assert_eq!(s.navigation_id, 2);
        s.observe_loading_state(false, true, false);
        assert_eq!(s.navigation_id, 2);
    }

    #[test]
    fn f50_redirects_are_bounded_and_keep_the_navigation_id() {
        let mut pending = SpaceState::new(Viewport::default());
        pending.begin_navigation("http://example.test/redirect".into());
        pending.mark_navigation_requested();
        pending.observe_redirect("http://example.test/two");
        assert!(pending.redirects.is_empty());
        pending.observe_navigation_start("http://example.test/two");
        assert_eq!(pending.redirects, vec!["http://example.test/two"]);
        assert_eq!(pending.navigation_id, 1);

        let mut s = SpaceState::new(Viewport::default());
        s.observe_navigation_start("http://example.test/start");
        let id = s.navigation_id;
        for index in 0..(MAX_REDIRECTS + 5) {
            s.observe_redirect(&format!("http://example.test/r{index}"));
        }
        assert_eq!(s.navigation_id, id);
        assert_eq!(s.redirects.len(), MAX_REDIRECTS);
        assert_eq!(
            s.redirects.last().unwrap(),
            &format!("http://example.test/r{}", MAX_REDIRECTS + 4)
        );

        // A new navigation clears the redirect chain.
        s.observe_load_end("http://example.test/start");
        s.observe_navigation_start("http://example.test/next");
        assert!(s.redirects.is_empty());
    }

    #[test]
    fn f50_failure_records_fail_and_ignores_error_page_reload() {
        let mut s = SpaceState::new(Viewport::default());
        s.begin_navigation("http://example.test/fail".into());
        s.observe_navigation_start("http://example.test/fail");
        let id = s.navigation_id;
        s.observe_load_failure("http://example.test/fail", "ERR_FAILED: boom");
        assert_eq!(s.phase, Phase::Failed);
        assert_eq!(s.error.as_deref(), Some("ERR_FAILED: boom"));
        assert_eq!(
            s.navigation_events.last().unwrap().event_type,
            NavigationEventType::Fail
        );
        assert_eq!(s.navigation_events.last().unwrap().navigation_id, id);

        // Chromium's internal error page triggers loading=true; it is not a new navigation.
        s.observe_loading_state(true, false, false);
        assert_eq!(s.navigation_id, id);
        assert_eq!(s.phase, Phase::Failed);
        s.observe_loading_state(false, false, false);
        assert_eq!(s.navigation_id, id);
        assert_eq!(s.phase, Phase::Failed);
    }

    #[test]
    fn f50_navigation_events_are_bounded_and_json_uses_contract_names() {
        let mut s = SpaceState::new(Viewport::default());
        for index in 0..20 {
            let url = format!("http://example.test/{index}");
            s.observe_navigation_start(&url);
            s.observe_address_change(&url);
            s.observe_title(&format!("Page {index}"));
            s.observe_load_end(&url);
        }
        assert_eq!(s.navigation_id, 20);
        assert_eq!(s.navigation_events.len(), MAX_NAVIGATION_EVENTS);
        assert!(
            s.navigation_events
                .windows(2)
                .all(|pair| pair[0].navigation_id <= pair[1].navigation_id)
        );
        assert_eq!(
            s.navigation_events.last().unwrap().event_type,
            NavigationEventType::Finish
        );

        let json = s.to_json(7);
        for field in [
            "navigationId",
            "requestedUrl",
            "url",
            "title",
            "canGoBack",
            "canGoForward",
            "navigationEvents",
            "redirects",
            "phase",
        ] {
            assert!(json.get(field).is_some(), "missing {field}: {json}");
        }
        assert_eq!(json["navigationId"], 20);
        assert_eq!(json["url"], "http://example.test/19");
        assert_eq!(json["title"], "Page 19");
        assert_eq!(
            json["navigationEvents"].as_array().unwrap().len(),
            MAX_NAVIGATION_EVENTS
        );
        let event = &json["navigationEvents"].as_array().unwrap()[0];
        assert!(event.get("navigationId").is_some());
        assert!(event.get("type").is_some());
        assert!(event.get("url").is_some());
    }

    #[test]
    fn f50_late_title_fills_navigation_events() {
        let mut s = SpaceState::new(Viewport::default());
        s.observe_navigation_start("http://example.test/late");
        s.observe_address_change("http://example.test/late");
        s.observe_load_end("http://example.test/late");
        assert!(
            s.navigation_events
                .iter()
                .filter(|event| event.event_type != NavigationEventType::Fail)
                .all(|event| event.title.is_none())
        );
        // CEF can deliver the title after loading=false; the events still learn it.
        s.observe_title("Late title");
        assert!(
            s.navigation_events
                .iter()
                .filter(|event| event.event_type != NavigationEventType::Fail)
                .all(|event| event.title.as_deref() == Some("Late title"))
        );
        assert_eq!(s.title, "Late title");
    }

    #[test]
    fn f49_typed_target_and_focus_errors() {
        let target = CommandError::no_target(12, 34);
        assert_eq!(target.code, "NO_TARGET");
        assert!(target.message.contains("12") && target.message.contains("34"));

        let focus = CommandError::no_focus();
        assert_eq!(focus.code, "NO_FOCUS");
        assert!(focus.message.to_lowercase().contains("focus"));

        let probe = CommandError::probe_failed("timeout");
        assert_eq!(probe.code, "PROBE_FAILED");
        assert!(probe.message.contains("timeout"));
    }

    #[test]
    fn f49_probe_payloads_are_validated() {
        let node = json!({
            "tag": "input",
            "role": "textbox",
            "name": "Value",
            "ref": "input#n",
            "rect": {"x": 20, "y": 20, "width": 300, "height": 40},
            "editable": true
        });

        let failed = json!({"error": "boom"});
        assert_eq!(parse_focus_probe(&failed).unwrap_err().code, "PROBE_FAILED");
        assert_eq!(parse_focus_probe(&json!({"focus": null})).unwrap(), None);
        assert_eq!(
            parse_focus_probe(&json!({"focus": node.clone()}))
                .unwrap()
                .unwrap()["tag"],
            "input"
        );
        let malformed = json!({"focus": {"tag": 1}});
        assert_eq!(
            parse_focus_probe(&malformed).unwrap_err().code,
            "PROBE_FAILED"
        );
        assert_eq!(
            parse_focus_probe(&json!({"unexpected": true}))
                .unwrap_err()
                .code,
            "PROBE_FAILED"
        );

        let (target, focus) =
            parse_click_probe(&json!({"target": node.clone(), "focus": null})).unwrap();
        assert_eq!(target.unwrap()["tag"], "input");
        assert!(focus.is_none());

        let (target, focus) =
            parse_click_probe(&json!({"target": null, "focus": node.clone()})).unwrap();
        assert!(target.is_none());
        assert_eq!(focus.unwrap()["ref"], "input#n");

        let error =
            parse_click_probe(&json!({"target": {"tag": "input"}, "focus": null})).unwrap_err();
        assert_eq!(error.code, "PROBE_FAILED");
    }

    #[test]
    fn f21_snapshot_command_serde_and_validation() {
        let request = command(r#"{"id":"1","method":"snapshot","params":{"space":"s"}}"#);
        match &request.command {
            Command::Snapshot {
                scope,
                role,
                text,
                limit,
                max_depth,
                include_values,
                cursor,
                ..
            } => {
                assert!(scope.is_none() && role.is_none() && text.is_none());
                assert_eq!(*limit, DEFAULT_SNAPSHOT_LIMIT);
                assert_eq!(*max_depth, DEFAULT_SNAPSHOT_DEPTH);
                assert!(!include_values);
                assert_eq!(*cursor, 0);
            }
            other => panic!("unexpected command: {other:?}"),
        }
        request.command.validate().unwrap();

        for (limit, depth) in [(0, 8), (501, 8), (100, 0), (100, 33)] {
            let error = Command::Snapshot {
                space: "s".into(),
                scope: None,
                role: None,
                text: None,
                limit,
                max_depth: depth,
                include_values: false,
                cursor: 0,
            }
            .validate()
            .unwrap_err();
            assert_eq!(
                error.code, "INVALID_ARGUMENT",
                "limit={limit} depth={depth}"
            );
        }
        assert!(
            serde_json::from_str::<Request>(
                r#"{"id":"1","method":"snapshot","params":{"space":"s","bogus":1}}"#
            )
            .is_err()
        );
    }

    fn snapshot_node(
        reference: &str,
        tag: &str,
        role: &str,
        name: &str,
        value: Option<&str>,
        sensitive: bool,
    ) -> SnapshotNode {
        SnapshotNode {
            reference: reference.into(),
            path: reference.into(),
            tag: tag.into(),
            role: role.into(),
            name: name.into(),
            value: value.map(str::to_string),
            rect: SnapshotRect {
                x: 1,
                y: 2,
                width: 30,
                height: 40,
            },
            editable: tag == "input",
            visible: true,
            depth: 0,
            child_count: 0,
            sensitive,
        }
    }

    fn snapshot_fixture() -> Vec<SnapshotNode> {
        vec![
            snapshot_node(
                "input#pw",
                "input",
                "textbox",
                "Password",
                Some("hunter2"),
                true,
            ),
            snapshot_node(
                "input#token",
                "input",
                "textbox",
                "API token",
                Some("tok-123"),
                false,
            ),
            snapshot_node(
                "input#email",
                "input",
                "textbox",
                "Email",
                Some("a@b.test"),
                false,
            ),
            snapshot_node("button#save", "button", "button", "Save", None, false),
            snapshot_node("input#q", "input", "textbox", "Query", Some("hello"), false),
        ]
    }

    #[test]
    fn f21_snapshot_filters_redaction_and_pagination() {
        let query = SnapshotQuery {
            limit: 3,
            include_values: true,
            ..Default::default()
        };
        let page = build_snapshot_page_with_budget(snapshot_fixture(), &query, false, 1_000_000);
        assert_eq!(page["derivation"], "dom-js");
        assert_eq!(page["count"], 3);
        assert_eq!(page["total"], 5);
        assert_eq!(page["truncated"], true);
        assert_eq!(page["nextCursor"], 3);
        let nodes = page["nodes"].as_array().unwrap();
        assert_eq!(nodes[0]["value"], "[redacted]");
        assert_eq!(nodes[1]["value"], "[redacted]");
        assert_eq!(nodes[2]["value"], "[redacted]");
        assert!(nodes[0].get("sensitive").is_none());

        // Page 2: cursor skips the first page; a normal query value survives.
        let query = SnapshotQuery {
            limit: 2,
            cursor: 3,
            include_values: true,
            ..Default::default()
        };
        let page = build_snapshot_page_with_budget(snapshot_fixture(), &query, false, 1_000_000);
        assert_eq!(page["count"], 2);
        assert_eq!(page["nextCursor"], serde_json::Value::Null);
        assert_eq!(page["nodes"][0]["role"], "button");
        assert_eq!(page["nodes"][1]["value"], "hello");

        // Values are omitted unless requested.
        let query = SnapshotQuery::default();
        let page = build_snapshot_page_with_budget(snapshot_fixture(), &query, false, 1_000_000);
        assert!(
            page["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .all(|node| node.get("value").is_none())
        );

        // Pure filters still apply after the page-derived probe.
        let query = SnapshotQuery {
            role: Some("button".into()),
            ..Default::default()
        };
        let page = build_snapshot_page_with_budget(snapshot_fixture(), &query, false, 1_000_000);
        assert_eq!(page["total"], 1);
        assert_eq!(page["nodes"][0]["name"], "Save");

        let query = SnapshotQuery {
            text: Some("api TOKEN".into()),
            ..Default::default()
        };
        let page = build_snapshot_page_with_budget(snapshot_fixture(), &query, false, 1_000_000);
        assert_eq!(page["total"], 1);
        assert_eq!(page["nodes"][0]["ref"], "input#token");

        // Output budget trims a page and reports the next cursor.
        let query = SnapshotQuery {
            limit: 5,
            include_values: true,
            ..Default::default()
        };
        let page = build_snapshot_page_with_budget(snapshot_fixture(), &query, false, 260);
        let count = page["count"].as_u64().unwrap();
        assert!(count < 5);
        assert_eq!(page["truncated"], true);
        assert_eq!(page["nextCursor"], count);
        assert!(serde_json::to_vec(&page).unwrap().len() <= 260);

        // A probe scan cut-off also marks the snapshot truncated.
        let page = build_snapshot_page_with_budget(
            snapshot_fixture(),
            &SnapshotQuery::default(),
            true,
            1_000_000,
        );
        assert_eq!(page["truncated"], true);
    }

    #[test]
    fn f25_wait_condition_serde_validation_and_url_modes() {
        let selector: WaitCondition =
            serde_json::from_str(r##"{"kind":"selector","selector":"#n"}"##).unwrap();
        assert_eq!(selector.kind_name(), "selector");
        selector.validate().unwrap();
        let text: WaitCondition = serde_json::from_str(r#"{"kind":"text","text":"hola"}"#).unwrap();
        assert_eq!(text.kind_name(), "text");
        let role: WaitCondition =
            serde_json::from_str(r#"{"kind":"role","role":"textbox","name":"Value"}"#).unwrap();
        role.validate().unwrap();
        let url: WaitCondition =
            serde_json::from_str(r#"{"kind":"url","url":"/two","mode":"equals"}"#).unwrap();
        assert!(matches!(
            url,
            WaitCondition::Url {
                mode: UrlMatchMode::Equals,
                ..
            }
        ));
        assert!(UrlMatchMode::Contains.matches("http://a/two?x=1", "/two"));
        assert!(!UrlMatchMode::Contains.matches("http://a/one", "/two"));
        assert!(UrlMatchMode::Equals.matches("http://a/two", "http://a/two"));
        assert!(!UrlMatchMode::Equals.matches("http://a/two?x=1", "http://a/two"));

        let all: WaitCondition = serde_json::from_str(
            r#"{"kind":"all","conditions":[{"kind":"load"},{"kind":"text","text":"x"}]}"#,
        )
        .unwrap();
        all.validate().unwrap();
        assert_eq!(all.kind_name(), "all");

        assert_eq!(
            WaitCondition::Selector {
                selector: "  ".into()
            }
            .validate()
            .unwrap_err()
            .code,
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            WaitCondition::All { conditions: vec![] }
                .validate()
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
        for unsupported in [
            WaitCondition::Response { url: None },
            WaitCondition::NetworkQuiet { idle_ms: Some(500) },
        ] {
            assert_eq!(
                unsupported.validate().unwrap_err().code,
                "UNSUPPORTED_CONDITION"
            );
        }

        let timeout = CommandError::wait_timeout(120, 100);
        assert_eq!(timeout.code, "WAIT_TIMEOUT");
        assert!(timeout.message.contains("120") && timeout.message.contains("100"));
    }

    #[test]
    fn f54_act_command_serde_validation_and_timeouts() {
        let request = command(
            r#"{"id":"1","method":"act","params":{"space":"s","action":{"kind":"click","x":10,"y":20}}}"#,
        );
        match &request.command {
            Command::Act {
                action,
                wait,
                timeout_ms,
                include,
                ..
            } => {
                assert_eq!(action.kind_name(), "click");
                assert!(wait.is_none());
                assert_eq!(*timeout_ms, DEFAULT_TIMEOUT_MS);
                assert!(!include.snapshot && !include.screenshot);
            }
            other => panic!("unexpected command: {other:?}"),
        }
        request.command.validate().unwrap();

        assert!(
            serde_json::from_str::<Request>(
                r#"{"id":"1","method":"act","params":{"space":"s","action":{"kind":"typ","text":"x"}}}"#
            )
            .is_err()
        );

        let with_controls = Command::Act {
            space: "s".into(),
            action: ActAction::Type {
                text: "a\rb".into(),
            },
            wait: None,
            timeout_ms: DEFAULT_TIMEOUT_MS,
            include: ActInclude::default(),
            lease: None,
        };
        assert_eq!(with_controls.validate().unwrap_err().code, "USE_PRESS");
        let bad_key = Command::Act {
            space: "s".into(),
            action: ActAction::Press {
                key: "Banana".into(),
            },
            wait: None,
            timeout_ms: DEFAULT_TIMEOUT_MS,
            include: ActInclude::default(),
            lease: None,
        };
        assert_eq!(bad_key.validate().unwrap_err().code, "INVALID_KEY");
        let bad_url = Command::Act {
            space: "s".into(),
            action: ActAction::Navigate {
                url: "file:///etc/passwd".into(),
            },
            wait: None,
            timeout_ms: DEFAULT_TIMEOUT_MS,
            include: ActInclude::default(),
            lease: None,
        };
        assert_eq!(bad_url.validate().unwrap_err().code, "COMMAND_ERROR");

        let unsupported = Command::Act {
            space: "s".into(),
            action: ActAction::Clear,
            wait: Some(WaitCondition::Response { url: None }),
            timeout_ms: DEFAULT_TIMEOUT_MS,
            include: ActInclude::default(),
            lease: None,
        };
        assert_eq!(
            unsupported.validate().unwrap_err().code,
            "UNSUPPORTED_CONDITION"
        );
        let too_long = Command::Wait {
            space: "s".into(),
            condition: WaitCondition::Load,
            timeout_ms: MAX_TIMEOUT_MS + 1,
            poll_ms: None,
        };
        assert_eq!(too_long.validate().unwrap_err().code, "INVALID_ARGUMENT");

        let timeout = CommandError::act_timeout(700, 500);
        assert_eq!(timeout.code, "ACT_TIMEOUT");
        assert!(timeout.message.contains("700") && timeout.message.contains("500"));
    }

    #[test]
    fn f22_reference_parsing_and_revision_validation() {
        for valid in ["r1", "r42", "r999999"] {
            validate_reference(valid).unwrap();
        }
        for invalid in ["", "r0", "r", "r-1", "1", "node", "R1", "r1x"] {
            assert_eq!(
                validate_reference(invalid).unwrap_err().code,
                "INVALID_ARGUMENT",
                "{invalid:?}"
            );
        }

        let mut state = SpaceState::new(Viewport::default());
        state.observe_navigation_start("http://example.test/one");
        state.record_snapshot(5);
        state.validate_ref_revision("r1", Some(5)).unwrap();
        assert_eq!(
            state.validate_ref_revision("r1", Some(4)).unwrap_err().code,
            "STALE_REFERENCE"
        );
        // A new document invalidates the previous snapshot revision.
        state.observe_load_end("http://example.test/one");
        state.mark_navigation_requested();
        state.observe_navigation_start("http://example.test/two");
        assert_eq!(
            state.validate_ref_revision("r1", Some(5)).unwrap_err().code,
            "STALE_REFERENCE"
        );

        let fresh = SpaceState::new(Viewport::default());
        assert_eq!(
            fresh.validate_ref_revision("r1", Some(0)).unwrap_err().code,
            "STALE_REFERENCE"
        );
        assert!(fresh.validate_ref_revision("r1", None).is_ok());

        let error = CommandError::stale_reference("r3", 4, 5);
        assert_eq!(error.code, "STALE_REFERENCE");
        assert!(error.message.contains("r3") && error.message.contains("4"));
    }

    #[test]
    fn f22_click_type_fill_clear_accept_refs_and_validate_conflicts() {
        let request = command(
            r#"{"id":"1","method":"click","params":{"space":"s","ref":"r4","revision":7,"button":"right","clickCount":2,"modifiers":{"control":true}}}"#,
        );
        match &request.command {
            Command::Click {
                reference,
                revision,
                button,
                click_count,
                modifiers,
                x,
                y,
                ..
            } => {
                assert_eq!(reference.as_deref(), Some("r4"));
                assert_eq!(*revision, Some(7));
                assert_eq!(*button, MouseButton::Right);
                assert_eq!(*click_count, 2);
                assert!(modifiers.control);
                assert!(x.is_none() && y.is_none());
            }
            other => panic!("unexpected command: {other:?}"),
        }
        request.command.validate().unwrap();

        let default_click =
            command(r#"{"id":"1","method":"click","params":{"space":"s","x":10,"y":20}}"#);
        match &default_click.command {
            Command::Click {
                button,
                click_count,
                modifiers,
                ..
            } => {
                assert_eq!(*button, MouseButton::Left);
                assert_eq!(*click_count, 1);
                assert_eq!(*modifiers, KeyModifiers::default());
            }
            other => panic!("unexpected command: {other:?}"),
        }

        for conflict in [
            Command::Click {
                space: "s".into(),
                x: Some(1),
                y: Some(2),
                reference: Some("r1".into()),
                revision: None,
                button: MouseButton::Left,
                click_count: 1,
                modifiers: KeyModifiers::default(),
                lease: None,
            },
            Command::Click {
                space: "s".into(),
                x: None,
                y: None,
                reference: None,
                revision: None,
                button: MouseButton::Left,
                click_count: 1,
                modifiers: KeyModifiers::default(),
                lease: None,
            },
        ] {
            assert_eq!(conflict.validate().unwrap_err().code, "INVALID_ARGUMENT");
        }

        let type_by_ref = Command::Type {
            space: "s".into(),
            text: "hola".into(),
            reference: Some("r2".into()),
            revision: Some(9),
            lease: None,
        };
        type_by_ref.validate().unwrap();
        let fill_by_ref = Command::Fill {
            space: "s".into(),
            text: "hola".into(),
            reference: Some("r2".into()),
            revision: None,
            lease: None,
        };
        fill_by_ref.validate().unwrap();
        let clear_by_ref = Command::Clear {
            space: "s".into(),
            reference: Some("r2".into()),
            revision: None,
            lease: None,
        };
        clear_by_ref.validate().unwrap();
        let malformed = Command::Type {
            space: "s".into(),
            text: "x".into(),
            reference: Some("nope".into()),
            revision: None,
            lease: None,
        };
        assert_eq!(malformed.validate().unwrap_err().code, "INVALID_ARGUMENT");
    }

    #[test]
    fn f23_select_hover_drag_serde_and_validation() {
        let select = command(
            r#"{"id":"1","method":"select","params":{"space":"s","ref":"r3","value":"b"}}"#,
        );
        match &select.command {
            Command::Select {
                reference,
                value,
                label,
                ..
            } => {
                assert_eq!(reference, "r3");
                assert_eq!(value.as_deref(), Some("b"));
                assert!(label.is_none());
            }
            other => panic!("unexpected command: {other:?}"),
        }
        select.command.validate().unwrap();

        for invalid in [
            Command::Select {
                space: "s".into(),
                reference: "r3".into(),
                revision: None,
                value: None,
                label: None,
                lease: None,
            },
            Command::Select {
                space: "s".into(),
                reference: "r3".into(),
                revision: None,
                value: Some("b".into()),
                label: Some("B".into()),
                lease: None,
            },
        ] {
            assert_eq!(invalid.validate().unwrap_err().code, "INVALID_ARGUMENT");
        }

        let hover_ref = command(
            r#"{"id":"1","method":"hover","params":{"space":"s","ref":"r1","revision":2}}"#,
        );
        hover_ref.command.validate().unwrap();
        let hover_point =
            command(r#"{"id":"1","method":"hover","params":{"space":"s","x":10,"y":20}}"#);
        hover_point.command.validate().unwrap();
        assert_eq!(
            Command::Hover {
                space: "s".into(),
                x: Some(10),
                y: Some(20),
                reference: Some("r1".into()),
                revision: None,
                lease: None,
            }
            .validate()
            .unwrap_err()
            .code,
            "INVALID_ARGUMENT"
        );

        let drag = command(
            r#"{"id":"1","method":"drag","params":{"space":"s","from":{"ref":"r1"},"to":{"x":50,"y":60},"steps":5}}"#,
        );
        drag.command.validate().unwrap();
        match &drag.command {
            Command::Drag {
                from, to, steps, ..
            } => {
                assert_eq!(from.reference.as_deref(), Some("r1"));
                assert_eq!(to.x, Some(50));
                assert_eq!(*steps, 5);
            }
            other => panic!("unexpected command: {other:?}"),
        }
        assert_eq!(
            Command::Drag {
                space: "s".into(),
                from: DragPoint {
                    x: None,
                    y: None,
                    reference: None
                },
                to: DragPoint {
                    x: Some(1),
                    y: Some(2),
                    reference: None
                },
                steps: 8,
                button: MouseButton::Left,
                modifiers: KeyModifiers::default(),
                revision: None,
                lease: None,
            }
            .validate()
            .unwrap_err()
            .code,
            "INVALID_ARGUMENT"
        );
    }

    #[test]
    fn f51_scroll_commands_and_edge_validation() {
        let absolute =
            command(r#"{"id":"1","method":"scrollTo","params":{"space":"s","x":0,"y":400}}"#);
        assert!(matches!(
            &absolute.command,
            Command::ScrollTo {
                x: Some(0),
                y: Some(400),
                ..
            }
        ));
        absolute.command.validate().unwrap();

        let by =
            command(r#"{"id":"1","method":"scrollBy","params":{"space":"s","dx":0,"dy":250}}"#);
        by.command.validate().unwrap();
        let edge =
            command(r#"{"id":"1","method":"scrollTo","params":{"space":"s","edge":"bottom"}}"#);
        assert!(matches!(
            &edge.command,
            Command::ScrollTo {
                edge: Some(ScrollEdge::Bottom),
                ..
            }
        ));
        edge.command.validate().unwrap();
        let by_ref = command(r#"{"id":"1","method":"scrollTo","params":{"space":"s","ref":"r2"}}"#);
        by_ref.command.validate().unwrap();

        assert_eq!(
            Command::ScrollTo {
                space: "s".into(),
                x: Some(0),
                y: Some(10),
                reference: Some("r2".into()),
                edge: None,
                revision: None,
                lease: None,
            }
            .validate()
            .unwrap_err()
            .code,
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            Command::ScrollTo {
                space: "s".into(),
                x: Some(-1),
                y: None,
                reference: None,
                edge: None,
                revision: None,
                lease: None,
            }
            .validate()
            .unwrap_err()
            .code,
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            Command::ScrollBy {
                space: "s".into(),
                dx: 0,
                dy: 10001,
                lease: None,
            }
            .validate()
            .unwrap_err()
            .code,
            "INVALID_ARGUMENT"
        );
        // Legacy scroll keeps positive = up and is intentionally still accepted.
        let legacy =
            command(r#"{"id":"1","method":"scroll","params":{"space":"s","delta_y":100}}"#);
        legacy.command.validate().unwrap();
    }

    #[test]
    fn f52_mouse_move_wheel_and_click_modifiers() {
        let move_cmd = command(
            r#"{"id":"1","method":"mouseMove","params":{"space":"s","x":10,"y":20,"modifiers":{"shift":true}}}"#,
        );
        match &move_cmd.command {
            Command::MouseMove {
                x, y, modifiers, ..
            } => {
                assert_eq!((*x, *y), (10, 20));
                assert!(modifiers.shift);
            }
            other => panic!("unexpected command: {other:?}"),
        }
        move_cmd.command.validate().unwrap();

        let wheel = command(
            r#"{"id":"1","method":"wheel","params":{"space":"s","x":10,"y":20,"deltaX":5,"deltaY":-120,"modifiers":{"alt":true}}}"#,
        );
        wheel.command.validate().unwrap();
        assert_eq!(
            Command::Wheel {
                space: "s".into(),
                x: 10,
                y: 20,
                delta_x: 20000,
                delta_y: 0,
                modifiers: KeyModifiers::default(),
                lease: None,
            }
            .validate()
            .unwrap_err()
            .code,
            "INVALID_ARGUMENT"
        );
        assert!(serde_json::from_str::<KeyModifiers>(r#"{"left":true}"#).is_err());
    }
    #[test]
    fn f20_lease_claim_expiry_and_safe_status() {
        let mut state = SpaceState::new(Viewport::default());
        state.observe_navigation_start("http://example.test/one");
        let expires = state.claim_lease("agent-a", 1_000, 100, "tok-a").unwrap();
        assert_eq!(expires, 1_100);
        assert_eq!(state.lease_status(200), (Some("agent-a"), Some(1_100)));
        assert_eq!(
            state
                .claim_lease("agent-b", 1_000, 200, "tok-b")
                .unwrap_err()
                .code,
            "LEASE_BUSY"
        );
        assert_eq!(
            state.check_lease(None, 200).unwrap_err().code,
            "LEASE_REQUIRED"
        );
        assert_eq!(
            state.check_lease(Some("wrong"), 200).unwrap_err().code,
            "LEASE_MISMATCH"
        );
        state.check_lease(Some("tok-a"), 200).unwrap();
        // Expiry clears lazily and allows a new claim.
        state.check_lease(None, 1_100).unwrap();
        assert_eq!(state.lease_status(1_100), (None, None));
        state.claim_lease("agent-b", 2_000, 1_100, "tok-b").unwrap();

        let json = state.to_json_at(7, 1_200);
        assert_eq!(json["leaseOwner"], "agent-b");
        assert_eq!(json["leaseExpiresAt"], 3_100);
        assert!(!json.to_string().contains("tok-b"), "{json}");
    }

    #[test]
    fn f20_lease_release_and_validation() {
        let mut state = SpaceState::new(Viewport::default());
        state
            .claim_lease("agent-a", 30_000, 1_000, "tok-a")
            .unwrap();
        assert_eq!(
            state.release_lease("wrong", 1_100).unwrap_err().code,
            "LEASE_MISMATCH"
        );
        state.release_lease("tok-a", 1_100).unwrap();
        state.check_lease(None, 1_100).unwrap();
        assert_eq!(
            state.release_lease("tok-a", 1_100).unwrap_err().code,
            "LEASE_MISMATCH"
        );

        for (owner, ttl) in [("", 30_000), ("a", 0), ("a", MAX_LEASE_TTL_MS + 1)] {
            assert_eq!(
                state
                    .claim_lease(owner, ttl, 1_000, "tok")
                    .unwrap_err()
                    .code,
                "INVALID_ARGUMENT"
            );
        }

        let claim = command(
            r#"{"id":"1","method":"space.claim","params":{"space":"s","owner":"agent-a"}}"#,
        );
        match &claim.command {
            Command::Claim { owner, ttl_ms, .. } => {
                assert_eq!(owner, "agent-a");
                assert_eq!(*ttl_ms, DEFAULT_LEASE_TTL_MS);
            }
            other => panic!("unexpected command: {other:?}"),
        }
        let release =
            command(r#"{"id":"1","method":"space.release","params":{"space":"s","lease":"tok"}}"#);
        assert!(matches!(&release.command, Command::Release { lease, .. } if lease == "tok"));
    }

    #[test]
    fn f20_mutating_commands_accept_an_optional_lease() {
        let click = command(
            r#"{"id":"1","method":"click","params":{"space":"s","x":1,"y":2,"lease":"tok"}}"#,
        );
        assert!(click.command.requires_lease());
        assert_eq!(click.command.lease_token(), Some("tok"));
        let status = command(r#"{"id":"1","method":"status","params":{"space":"s"}}"#);
        assert!(!status.command.requires_lease());
        assert_eq!(status.command.lease_token(), None);
        let close =
            command(r#"{"id":"1","method":"space.close","params":{"space":"s","lease":"tok"}}"#);
        assert!(close.command.requires_lease());
        assert_eq!(close.command.lease_token(), Some("tok"));
        let claim =
            command(r#"{"id":"1","method":"space.claim","params":{"space":"s","owner":"a"}}"#);
        assert!(!claim.command.requires_lease());
    }
    #[test]
    fn f20_every_mutating_command_accepts_a_lease() {
        let mutating = [
            r#"{"id":"1","method":"navigate","params":{"space":"s","url":"http://a","lease":"tok"}}"#,
            r#"{"id":"1","method":"viewport","params":{"space":"s","viewport":{"width":400,"height":300},"lease":"tok"}}"#,
            r#"{"id":"1","method":"click","params":{"space":"s","x":1,"y":2,"lease":"tok"}}"#,
            r#"{"id":"1","method":"type","params":{"space":"s","text":"x","lease":"tok"}}"#,
            r#"{"id":"1","method":"press","params":{"space":"s","key":"Enter","lease":"tok"}}"#,
            r#"{"id":"1","method":"fill","params":{"space":"s","text":"x","lease":"tok"}}"#,
            r#"{"id":"1","method":"clear","params":{"space":"s","lease":"tok"}}"#,
            r#"{"id":"1","method":"select","params":{"space":"s","ref":"r1","value":"b","lease":"tok"}}"#,
            r#"{"id":"1","method":"hover","params":{"space":"s","x":1,"y":2,"lease":"tok"}}"#,
            r#"{"id":"1","method":"drag","params":{"space":"s","from":{"x":1,"y":2},"to":{"x":3,"y":4},"lease":"tok"}}"#,
            r#"{"id":"1","method":"mouseMove","params":{"space":"s","x":1,"y":2,"lease":"tok"}}"#,
            r#"{"id":"1","method":"wheel","params":{"space":"s","x":1,"y":2,"deltaY":-100,"lease":"tok"}}"#,
            r#"{"id":"1","method":"scroll","params":{"space":"s","delta_y":-100,"lease":"tok"}}"#,
            r#"{"id":"1","method":"scrollTo","params":{"space":"s","y":10,"lease":"tok"}}"#,
            r#"{"id":"1","method":"scrollBy","params":{"space":"s","dy":10,"lease":"tok"}}"#,
            r#"{"id":"1","method":"back","params":{"space":"s","lease":"tok"}}"#,
            r#"{"id":"1","method":"forward","params":{"space":"s","lease":"tok"}}"#,
            r#"{"id":"1","method":"reload","params":{"space":"s","lease":"tok"}}"#,
            r#"{"id":"1","method":"act","params":{"space":"s","action":{"kind":"clear"},"lease":"tok"}}"#,
            r#"{"id":"1","method":"space.close","params":{"space":"s","lease":"tok"}}"#,
        ];
        for json in mutating {
            let request = command(json);
            assert!(request.command.requires_lease(), "{json}");
            assert_eq!(request.command.lease_token(), Some("tok"), "{json}");
        }
        for json in [
            r#"{"id":"1","method":"capabilities"}"#,
            r#"{"id":"1","method":"space.list"}"#,
            r#"{"id":"1","method":"status","params":{"space":"s"}}"#,
            r#"{"id":"1","method":"screenshot","params":{"space":"s"}}"#,
            r#"{"id":"1","method":"snapshot","params":{"space":"s"}}"#,
            r#"{"id":"1","method":"wait","params":{"space":"s","condition":{"kind":"load"}}}"#,
        ] {
            let request = command(json);
            assert!(!request.command.requires_lease(), "{json}");
        }
    }
    #[test]
    fn f19_plan_schema_defaults_and_validation() {
        let request = command(
            r#"{"id":"1","method":"plan","params":{"space":"s","steps":[{"op":"navigate","url":"http://a"},{"op":"wait","condition":{"kind":"load"}}]}}"#,
        );
        match &request.command {
            Command::Plan {
                deadline_ms,
                stop_on_error,
                variables,
                steps,
                lease,
                ..
            } => {
                assert_eq!(*deadline_ms, DEFAULT_PLAN_DEADLINE_MS);
                assert!(*stop_on_error);
                assert!(variables.is_empty());
                assert!(lease.is_none());
                assert_eq!(steps.len(), 2);
            }
            other => panic!("unexpected command: {other:?}"),
        }
        request.command.validate().unwrap();
        assert!(request.command.requires_lease());

        let step = PlanStep::Navigate {
            url: "http://a".into(),
            as_var: None,
        };
        let too_many = Command::Plan {
            space: "s".into(),
            lease: None,
            deadline_ms: DEFAULT_PLAN_DEADLINE_MS,
            stop_on_error: true,
            variables: BTreeMap::new(),
            steps: vec![step; MAX_PLAN_STEPS + 1],
        };
        assert_eq!(too_many.validate().unwrap_err().code, "INVALID_ARGUMENT");
        for deadline in [0, MAX_PLAN_DEADLINE_MS + 1] {
            let plan = Command::Plan {
                space: "s".into(),
                lease: None,
                deadline_ms: deadline,
                stop_on_error: true,
                variables: BTreeMap::new(),
                steps: vec![PlanStep::Press {
                    key: "Escape".into(),
                    as_var: None,
                }],
            };
            assert_eq!(plan.validate().unwrap_err().code, "INVALID_ARGUMENT");
        }
        let mut variables = BTreeMap::new();
        variables.insert("bad-name".into(), "x".into());
        let plan = Command::Plan {
            space: "s".into(),
            lease: None,
            deadline_ms: DEFAULT_PLAN_DEADLINE_MS,
            stop_on_error: true,
            variables,
            steps: vec![PlanStep::Press {
                key: "Escape".into(),
                as_var: None,
            }],
        };
        assert_eq!(plan.validate().unwrap_err().code, "INVALID_ARGUMENT");
        assert!(
            serde_json::from_str::<Request>(
                r#"{"id":"1","method":"plan","params":{"space":"s","steps":[{"op":"evil"}]}}"#
            )
            .is_err()
        );
    }

    #[test]
    fn f19_variable_interpolation_is_single_pass_and_strict() {
        let mut variables = BTreeMap::new();
        variables.insert("base".into(), "http://a".into());
        variables.insert("name".into(), "Ada".into());
        variables.insert("nested".into(), "${base}".into());
        assert_eq!(
            interpolate("${base}/login", &variables).unwrap(),
            "http://a/login"
        );
        assert_eq!(interpolate("hola ${name}", &variables).unwrap(), "hola Ada");
        // Variable values are not recursively expanded.
        assert_eq!(interpolate("${nested}", &variables).unwrap(), "${base}");
        assert_eq!(
            interpolate("${missing}", &variables).unwrap_err().code,
            "PLAN_VARIABLE_MISSING"
        );
        assert_eq!(
            interpolate("${unterminated", &variables).unwrap_err().code,
            "INVALID_ARGUMENT"
        );
        assert!(valid_variable_name("agent_1"));
        for invalid in ["", "1x", "a-b", "a b", "${x}"] {
            assert!(!valid_variable_name(invalid), "{invalid:?}");
        }

        let step: PlanStep = serde_json::from_str(
            r#"{"op":"fill","text":"hola ${name}","ref":"${ref}","revision":3,"as":"result"}"#,
        )
        .unwrap();
        variables.insert("ref".into(), "r7".into());
        let filled = step.interpolate(&variables).unwrap();
        match filled {
            PlanStep::Fill {
                text,
                reference,
                revision,
                as_var,
                ..
            } => {
                assert_eq!(text, "hola Ada");
                assert_eq!(reference.as_deref(), Some("r7"));
                assert_eq!(revision, Some(3));
                assert_eq!(as_var.as_deref(), Some("result"));
            }
            other => panic!("unexpected step: {other:?}"),
        }

        let wait: PlanStep = serde_json::from_str(
            r#"{"op":"wait","condition":{"kind":"all","conditions":[{"kind":"selector","selector":".${name}"},{"kind":"url","url":"${base}/x"}]}}"#,
        )
        .unwrap();
        let wait = wait.interpolate(&variables).unwrap();
        match wait {
            PlanStep::Wait { condition, .. } => match condition {
                WaitCondition::All { conditions } => {
                    assert!(
                        matches!(&conditions[0], WaitCondition::Selector { selector } if selector == ".Ada")
                    );
                    assert!(
                        matches!(&conditions[1], WaitCondition::Url { url, .. } if url == "http://a/x")
                    );
                }
                other => panic!("unexpected condition: {other:?}"),
            },
            other => panic!("unexpected step: {other:?}"),
        }
    }

    #[test]
    fn f19_step_validation_and_wait_budget() {
        let wait: PlanStep =
            serde_json::from_str(r#"{"op":"wait","condition":{"kind":"load"}}"#).unwrap();
        let command = wait.to_command("s", None, 300).unwrap();
        match command {
            Command::Wait { timeout_ms, .. } => assert_eq!(timeout_ms, 300),
            other => panic!("unexpected command: {other:?}"),
        }
        let wait_with_timeout: PlanStep =
            serde_json::from_str(r#"{"op":"wait","condition":{"kind":"load"},"timeoutMs":5000}"#)
                .unwrap();
        match wait_with_timeout.to_command("s", None, 250).unwrap() {
            Command::Wait { timeout_ms, .. } => assert_eq!(timeout_ms, 250),
            other => panic!("unexpected command: {other:?}"),
        }
        assert_eq!(
            wait_with_timeout.to_command("s", None, 0).unwrap_err().code,
            "PLAN_TIMEOUT"
        );
        assert!(should_stop_plan(true, true));
        assert!(!should_stop_plan(true, false));
        assert!(!should_stop_plan(false, true));

        let invalid_selector: PlanStep = serde_json::from_str(
            r#"{"op":"wait","condition":{"kind":"selector","selector":"  "}}"#,
        )
        .unwrap();
        assert_eq!(
            invalid_selector.validate().unwrap_err().code,
            "INVALID_ARGUMENT"
        );
        let invalid_ref: PlanStep =
            serde_json::from_str(r#"{"op":"click","ref":"not-a-ref","as":"result"}"#).unwrap();
        assert_eq!(invalid_ref.validate().unwrap_err().code, "INVALID_ARGUMENT");
        let invalid_as: PlanStep =
            serde_json::from_str(r#"{"op":"press","key":"Escape","as":"bad-name"}"#).unwrap();
        assert_eq!(invalid_as.validate().unwrap_err().code, "INVALID_ARGUMENT");

        // Placeholders are allowed in URL, key and ref fields; validation uses neutral
        // values and the interpolated command is validated at execution time.
        for step in [
            r#"{"op":"navigate","url":"${base}/login"}"#,
            r#"{"op":"press","key":"${key}"}"#,
            r#"{"op":"click","ref":"${ref}"}"#,
            r#"{"op":"fill","text":"hola","ref":"${ref}"}"#,
        ] {
            let step: PlanStep = serde_json::from_str(step).unwrap();
            step.validate().unwrap();
        }
    }

    #[test]
    fn f19_all_supported_step_ops_validate() {
        for json in [
            r#"{"op":"navigate","url":"http://a"}"#,
            r#"{"op":"wait","condition":{"kind":"selector","selector":".n"}}"#,
            r#"{"op":"click","x":1,"y":2}"#,
            r#"{"op":"click","ref":"r1","revision":0}"#,
            r#"{"op":"type","text":"x"}"#,
            r#"{"op":"fill","text":"x","ref":"r1"}"#,
            r#"{"op":"clear","ref":"r1"}"#,
            r#"{"op":"press","key":"Enter"}"#,
            r#"{"op":"select","ref":"r1","value":"b"}"#,
            r#"{"op":"select","ref":"r1","label":"Beta"}"#,
            r#"{"op":"hover","x":1,"y":2}"#,
            r#"{"op":"hover","ref":"r1"}"#,
            r#"{"op":"drag","from":{"ref":"r1"},"to":{"x":20,"y":30},"steps":4}"#,
            r#"{"op":"scrollTo","edge":"bottom"}"#,
            r#"{"op":"scrollTo","ref":"r1"}"#,
            r#"{"op":"scrollBy","dy":100}"#,
            r#"{"op":"snapshot","limit":10,"as":"snap"}"#,
            r#"{"op":"screenshot","as":"shot"}"#,
        ] {
            let step: PlanStep = serde_json::from_str(json).unwrap();
            step.validate()
                .unwrap_or_else(|error| panic!("{json}: {error:?}"));
        }
    }
    #[test]
    fn f30_capture_bounds_reject_oversized_dimensions() {
        assert!(validate_capture_size(8192, 2048).is_ok());
        let error = validate_capture_size(8193, 1).unwrap_err();
        assert_eq!(error.code, "CAPTURE_TOO_LARGE");
        assert!(error.message.contains("8193x1"), "{}", error.message);
        let error = validate_capture_size(4097, 4096).unwrap_err();
        assert_eq!(error.code, "CAPTURE_TOO_LARGE");
        assert!(error.message.contains("4097x4096"), "{}", error.message);
        assert_eq!(
            validate_capture_size(0, 10).unwrap_err().code,
            "CAPTURE_TOO_LARGE"
        );
        assert_eq!(
            CaptureImage::new(8193, 1, vec![0; 8193 * 4])
                .unwrap_err()
                .code,
            "CAPTURE_TOO_LARGE"
        );
        assert_eq!(
            CaptureImage::new(2, 2, vec![0; 15]).unwrap_err().code,
            "INVALID_CAPTURE_IMAGE"
        );
    }

    #[test]
    fn f30_crop_is_bounded_and_pixel_exact() {
        let mut rgba = vec![0u8; 4 * 3 * 4];
        for y in 0..3u32 {
            for x in 0..4u32 {
                let offset = ((y * 4 + x) * 4) as usize;
                rgba[offset] = (x * 10) as u8;
                rgba[offset + 1] = (y * 10) as u8;
                rgba[offset + 2] = 99;
                rgba[offset + 3] = 255;
            }
        }
        let image = CaptureImage::new(4, 3, rgba).unwrap();
        let crop = image
            .crop(&CaptureClip {
                x: 1,
                y: 1,
                width: 2,
                height: 2,
            })
            .unwrap();
        assert_eq!((crop.width, crop.height), (2, 2));
        assert_eq!(&crop.rgba[0..4], &[10, 10, 99, 255]);
        assert_eq!(&crop.rgba[4..8], &[20, 10, 99, 255]);
        let edge = image
            .crop(&CaptureClip {
                x: 3,
                y: 2,
                width: 1,
                height: 1,
            })
            .unwrap();
        assert_eq!(&edge.rgba[0..4], &[30, 20, 99, 255]);

        for clip in [
            CaptureClip {
                x: 0,
                y: 0,
                width: 0,
                height: 1,
            },
            CaptureClip {
                x: -1,
                y: 0,
                width: 1,
                height: 1,
            },
        ] {
            let error = image.crop(&clip).unwrap_err();
            assert_eq!(error.code, "INVALID_CAPTURE_CLIP", "{error:?}");
        }
        let outside = image
            .crop(&CaptureClip {
                x: 3,
                y: 1,
                width: 2,
                height: 2,
            })
            .unwrap_err();
        assert_eq!(outside.code, "CAPTURE_CLIP_OUT_OF_BOUNDS");
        assert!(outside.message.contains("4x3"), "{}", outside.message);
    }

    #[test]
    fn f30_stitch_copies_tiles_without_overruns() {
        let red = CaptureImage::new(2, 2, [255, 0, 0, 255].repeat(4)).unwrap();
        let blue = CaptureImage::new(1, 2, [0, 0, 255, 255].repeat(2)).unwrap();
        let image = stitch_capture(
            3,
            2,
            &[
                CaptureTile {
                    x: 0,
                    y: 0,
                    image: red,
                },
                CaptureTile {
                    x: 2,
                    y: 0,
                    image: blue,
                },
            ],
        )
        .unwrap();
        assert_eq!((image.width, image.height), (3, 2));
        assert_eq!(&image.rgba[0..4], &[255, 0, 0, 255]);
        assert_eq!(&image.rgba[(2 * 4)..(2 * 4 + 4)], &[0, 0, 255, 255]);
        assert_eq!(&image.rgba[(3 * 4)..(3 * 4 + 4)], &[255, 0, 0, 255]);

        let overflow = stitch_capture(
            3,
            2,
            &[CaptureTile {
                x: 2,
                y: 0,
                image: CaptureImage::new(2, 1, vec![0; 8]).unwrap(),
            }],
        )
        .unwrap_err();
        assert_eq!(overflow.code, "CAPTURE_TILE_OUT_OF_BOUNDS");
        assert_eq!(
            stitch_capture(3, 2, &[]).unwrap_err().code,
            "INVALID_CAPTURE_IMAGE"
        );
    }

    #[test]
    fn f30_cursor_overlay_is_clipped_and_branded() {
        let mut image = CaptureImage::new(40, 40, [0, 0, 0, 255].repeat(40 * 40)).unwrap();
        assert!(image.overlay_cursor(10, 10));
        let mut canal = 0;
        let mut sal = 0;
        for pixel in image.rgba.chunks_exact(4) {
            if pixel[0..3] == [theme::CANAL.r, theme::CANAL.g, theme::CANAL.b] {
                canal += 1;
            }
            if pixel[0..3] == [theme::SAL.r, theme::SAL.g, theme::SAL.b] {
                sal += 1;
            }
            assert_eq!(pixel[3], 255);
        }
        assert!(canal > 20, "canal pixels: {canal}");
        assert!(sal > 5, "sal pixels: {sal}");
        assert!(!image.overlay_cursor(-100, -100));
        assert!(image.overlay_cursor(-2, -2));
    }

    #[test]
    fn f30_screenshot_mode_validation_and_backward_compatibility() {
        let legacy: Request = serde_json::from_str(
            r#"{"id":"1","method":"screenshot","params":{"space":"s","min_generation":7}}"#,
        )
        .unwrap();
        match &legacy.command {
            Command::Screenshot {
                mode,
                cursor,
                format,
                min_generation,
                ..
            } => {
                assert_eq!(*mode, CaptureMode::Viewport);
                assert!(!*cursor);
                assert_eq!(format, "png");
                assert_eq!(*min_generation, Some(7));
            }
            other => panic!("unexpected command: {other:?}"),
        }
        legacy.command.validate().unwrap();

        let element: Request = serde_json::from_str(
            r#"{"id":"1","method":"screenshot","params":{"space":"s","mode":"element","ref":"r12","revision":4}}"#,
        )
        .unwrap();
        element.command.validate().unwrap();
        let clip: Request = serde_json::from_str(
            r#"{"id":"1","method":"screenshot","params":{"space":"s","mode":"clip","clip":{"x":1,"y":2,"width":30,"height":40}}}"#,
        )
        .unwrap();
        clip.command.validate().unwrap();

        for (json, code) in [
            (
                r#"{"id":"1","method":"screenshot","params":{"space":"s","format":"jpeg"}}"#,
                "UNSUPPORTED_FORMAT",
            ),
            (
                r#"{"id":"1","method":"screenshot","params":{"space":"s","format":"webp"}}"#,
                "UNSUPPORTED_FORMAT",
            ),
            (
                r#"{"id":"1","method":"screenshot","params":{"space":"s","mode":"element"}}"#,
                "INVALID_ARGUMENT",
            ),
            (
                r#"{"id":"1","method":"screenshot","params":{"space":"s","mode":"element","ref":"bad"}}"#,
                "INVALID_ARGUMENT",
            ),
            (
                r#"{"id":"1","method":"screenshot","params":{"space":"s","mode":"clip"}}"#,
                "INVALID_ARGUMENT",
            ),
            (
                r#"{"id":"1","method":"screenshot","params":{"space":"s","mode":"clip","clip":{"x":-1,"y":0,"width":2,"height":2}}}"#,
                "INVALID_CAPTURE_CLIP",
            ),
            (
                r#"{"id":"1","method":"screenshot","params":{"space":"s","mode":"fullPage","minGeneration":1}}"#,
                "INVALID_ARGUMENT",
            ),
            (
                r#"{"id":"1","method":"screenshot","params":{"space":"s","mode":"viewport","clip":{"x":0,"y":0,"width":2,"height":2}}}"#,
                "INVALID_ARGUMENT",
            ),
            (
                r#"{"id":"1","method":"screenshot","params":{"space":"s","mode":"clip","clip":{"x":0,"y":0,"width":9000,"height":2}}}"#,
                "CAPTURE_TOO_LARGE",
            ),
        ] {
            let request: Request = serde_json::from_str(json).unwrap();
            assert_eq!(request.command.validate().unwrap_err().code, code, "{json}");
        }
    }
    fn resource_record(
        id: u64,
        url: &str,
        resource_type: &str,
        status: Option<i32>,
        started_at_ms: u64,
    ) -> ResourceRecord {
        ResourceRecord {
            id,
            url: url.to_string(),
            method: "GET".into(),
            resource_type: resource_type.into(),
            mime: Some("application/octet-stream".into()),
            status,
            error: None,
            initiator: Some("https://example.test/?token=init".into()),
            started_at_ms,
            duration_ms: Some(12),
            received_bytes: Some(100),
            cache_control: None,
            expires: None,
            age: None,
            redirects: Vec::new(),
            main_frame: Some(false),
            is_navigation: false,
            completed: true,
        }
    }

    #[test]
    fn f26_redaction_removes_sensitive_query_values_and_console_secrets() {
        let redacted = redact_url(
            "https://example.test/path?token=abc123&ok=1&email=me%40example.test&api_key=k&session=s",
        );
        assert!(
            redacted.contains("token=%5Bredacted%5D") || redacted.contains("token=[redacted]"),
            "{redacted}"
        );
        assert!(!redacted.contains("abc123"), "{redacted}");
        assert!(!redacted.contains("me%40example.test"), "{redacted}");
        assert!(!redacted.contains("api_key=k"), "{redacted}");
        assert!(!redacted.contains("session=s"), "{redacted}");
        assert!(redacted.contains("ok=1"), "{redacted}");

        let console = redact_console_message(
            "password=hunter2 token: abc123 Authorization: Bearer topsecret",
        );
        assert!(!console.contains("hunter2"), "{console}");
        assert!(!console.contains("abc123"), "{console}");
        assert!(!console.contains("topsecret"), "{console}");
        assert!(console.contains("redacted"), "{console}");
        let (long, truncated) =
            sanitize_console_message(&"x".repeat(MAX_CONSOLE_MESSAGE_BYTES + 100));
        assert!(truncated);
        assert!(long.len() <= MAX_CONSOLE_MESSAGE_BYTES);
        assert!(long.ends_with("[truncated]"), "{long}");
    }

    #[test]
    fn f26_resource_filters_pagination_and_summary() {
        let mut buffer = ResourceBuffer::default();
        for (index, (kind, status, started)) in [
            ("script", Some(200), 10),
            ("stylesheet", Some(404), 20),
            ("image", Some(200), 30),
            ("script", Some(500), 40),
        ]
        .into_iter()
        .enumerate()
        {
            let mut record = resource_record(
                index as u64 + 1,
                &format!("https://example.test/{kind}?token=secret{index}&id={index}"),
                kind,
                status,
                started,
            );
            record.mime = Some(match kind {
                "script" => "application/javascript".into(),
                "stylesheet" => "text/css".into(),
                _ => "image/png".into(),
            });
            buffer.start(record);
        }
        assert_eq!(buffer.records().len(), 4);
        assert!(buffer.records()[0].url.contains("redacted"));
        assert!(
            buffer.records()[0]
                .initiator
                .as_deref()
                .unwrap()
                .contains("redacted")
        );

        let all = ResourceQuery {
            limit: 2,
            ..ResourceQuery::default()
        };
        let page = buffer.query(&all);
        assert_eq!(page["count"], 2);
        assert_eq!(page["total"], 4);
        assert_eq!(page["nextCursor"], 2);
        assert_eq!(page["truncated"], true);
        assert_eq!(page["uniqueUrls"], 4);

        let filtered = ResourceQuery {
            resource_type: Some("script".into()),
            status: Some(200),
            limit: 50,
            ..ResourceQuery::default()
        };
        let page = buffer.query(&filtered);
        assert_eq!(page["total"], 1);
        assert_eq!(page["records"][0]["resourceType"], "script");

        let since = ResourceQuery {
            since: Some(25),
            limit: 50,
            ..ResourceQuery::default()
        };
        let page = buffer.query(&since);
        assert_eq!(page["total"], 2);

        let url = ResourceQuery {
            url_contains: Some("style".into()),
            limit: 50,
            ..ResourceQuery::default()
        };
        assert_eq!(buffer.query(&url)["total"], 1);

        let summary = ResourceQuery {
            summary_only: true,
            limit: 50,
            ..ResourceQuery::default()
        };
        let page = buffer.query(&summary);
        assert_eq!(page["summary"]["total"], 4);
        assert_eq!(page["summary"]["uniqueUrls"], 4);
        assert_eq!(page["summary"]["byType"]["script"], 2);
        assert_eq!(page["summary"]["byMime"]["script"], 2);
        assert_eq!(page["summary"]["byStatus"]["4xx"], 1);
        assert!(page.get("records").is_none());
    }

    #[test]
    fn f26_resource_buffer_is_bounded() {
        let mut buffer = ResourceBuffer::default();
        for index in 0..(MAX_RESOURCES + 5) {
            buffer.start(resource_record(
                index as u64,
                &format!("https://example.test/{index}"),
                "other",
                Some(200),
                index as u64,
            ));
        }
        assert_eq!(buffer.records().len(), MAX_RESOURCES);
        assert_eq!(buffer.dropped(), 5);
        assert_eq!(buffer.records()[0].id, 5);
    }

    #[test]
    fn f26_console_filtering_redaction_and_bounds() {
        let mut buffer = ConsoleBuffer::default();
        buffer.push(
            "error",
            Some("https://example.test/app.js?token=source-secret"),
            Some(7),
            "password=hunter2 boom",
            10,
        );
        buffer.push("info", None, None, "hello", 20);
        let errors = buffer.query(Some("error"), None, 10);
        assert_eq!(errors["count"], 1);
        let record = &errors["records"][0];
        assert!(!record["message"].as_str().unwrap().contains("hunter2"));
        assert!(!record["source"].as_str().unwrap().contains("source-secret"));
        assert_eq!(record["line"], 7);
        assert_eq!(record["level"], "error");
        for index in 0..MAX_CONSOLE_MESSAGES {
            buffer.push(
                "log",
                None,
                None,
                &format!("message {index}"),
                30 + index as u64,
            );
        }
        assert_eq!(buffer.messages().len(), MAX_CONSOLE_MESSAGES);
        assert!(buffer.dropped() >= 2);
        let recent = buffer.query(None, Some(30 + MAX_CONSOLE_MESSAGES as u64 - 2), 10);
        assert_eq!(recent["count"], 2);
    }

    #[test]
    fn f26_mime_and_resource_type_mapping() {
        assert_eq!(mime_family("text/css; charset=utf-8"), "stylesheet");
        assert_eq!(mime_family("application/javascript"), "script");
        assert_eq!(mime_family("text/javascript"), "script");
        assert_eq!(mime_family("image/png"), "image");
        assert_eq!(mime_family("font/woff2"), "font");
        assert_eq!(mime_family("application/json"), "json");
        assert_eq!(mime_family("text/html"), "document");
        assert_eq!(mime_family("video/mp4"), "media");
        assert_eq!(mime_family("application/octet-stream"), "other");
    }

    #[test]
    fn f26_commands_validate_resources_console_and_assets() {
        for json in [
            r#"{"id":"1","method":"resources","params":{"space":"s","limit":20,"since":5,"type":"script","status":200,"urlContains":"app","summaryOnly":true}}"#,
            r#"{"id":"1","method":"console","params":{"space":"s","level":"error","since":5,"limit":20,"clear":false}}"#,
            r#"{"id":"1","method":"assets","params":{"space":"s"}}"#,
        ] {
            let request: Request = serde_json::from_str(json).unwrap();
            request.command.validate().unwrap();
        }
        for json in [
            r#"{"id":"1","method":"resources","params":{"space":"s","limit":0}}"#,
            r#"{"id":"1","method":"resources","params":{"space":"s","limit":501}}"#,
            r#"{"id":"1","method":"console","params":{"space":"s","limit":0}}"#,
            r#"{"id":"1","method":"console","params":{"space":"s","level":"nope"}}"#,
        ] {
            let request: Request = serde_json::from_str(json).unwrap();
            assert_eq!(
                request.command.validate().unwrap_err().code,
                "INVALID_ARGUMENT",
                "{json}"
            );
        }
    }
    #[test]
    fn f29_emulation_patch_validation_and_merge() {
        let patch = EmulationState {
            dpr: Some(2.0),
            user_agent: Some("NautazTest/1.0".into()),
            accept_language: Some("en-US,en;q=0.9".into()),
            timezone: Some("America/New_York".into()),
            color_scheme: Some("dark".into()),
            reduced_motion: Some("reduce".into()),
            touch: Some(true),
        };
        validate_emulation_patch(&patch, false).unwrap();
        let mut state = EmulationState::default();
        merge_emulation(&mut state, &patch);
        assert_eq!(state.dpr, Some(2.0));
        assert_eq!(state.color_scheme.as_deref(), Some("dark"));
        assert_eq!(state.touch, Some(true));
        state.reset();
        assert_eq!(state, EmulationState::default());

        for patch in [
            EmulationState {
                dpr: Some(0.0),
                ..Default::default()
            },
            EmulationState {
                dpr: Some(5.0),
                ..Default::default()
            },
            EmulationState {
                user_agent: Some("x".repeat(1025)),
                ..Default::default()
            },
            EmulationState {
                accept_language: Some("x".repeat(201)),
                ..Default::default()
            },
            EmulationState {
                timezone: Some(" ".into()),
                ..Default::default()
            },
            EmulationState {
                color_scheme: Some("sepia".into()),
                ..Default::default()
            },
            EmulationState {
                reduced_motion: Some("sometimes".into()),
                ..Default::default()
            },
        ] {
            assert_eq!(
                validate_emulation_patch(&patch, false).unwrap_err().code,
                "INVALID_EMULATION",
                "{patch:?}"
            );
        }
        assert_eq!(
            validate_emulation_patch(&EmulationState::default(), false)
                .unwrap_err()
                .code,
            "INVALID_EMULATION"
        );
        assert_eq!(
            validate_emulation_patch(
                &EmulationState {
                    dpr: Some(2.0),
                    ..Default::default()
                },
                true
            )
            .unwrap_err()
            .code,
            "INVALID_EMULATION"
        );
        validate_emulation_patch(&EmulationState::default(), true).unwrap();
    }

    #[test]
    fn f29_emulation_status_shape_and_lease_gate() {
        let state = SpaceState::new(Viewport::default());
        let json = state.to_json(0);
        assert!(json["emulation"].is_object(), "{json}");
        assert!(json["emulation"]["dpr"].is_null());
        assert!(json["emulation"]["userAgent"].is_null());
        let request: Request = serde_json::from_str(
            r#"{"id":"1","method":"emulation","params":{"space":"s","dpr":1.5,"userAgent":"X","acceptLanguage":"es-ES","timezone":"UTC","colorScheme":"light","reducedMotion":"no-preference","touch":false}}"#,
        )
        .unwrap();
        request.command.validate().unwrap();
        assert!(request.command.requires_lease());
    }

    #[test]
    fn f29_emulation_command_validation_and_reset() {
        for json in [
            r#"{"id":"1","method":"emulation","params":{"space":"s","reset":true}}"#,
            r#"{"id":"1","method":"emulation","params":{"space":"s","dpr":2.0}}"#,
            r#"{"id":"1","method":"emulation","params":{"space":"s","colorScheme":"dark","reducedMotion":"reduce"}}"#,
        ] {
            let request: Request = serde_json::from_str(json).unwrap();
            request.command.validate().unwrap();
        }
        for (json, code) in [
            (
                r#"{"id":"1","method":"emulation","params":{"space":"s"}}"#,
                "INVALID_EMULATION",
            ),
            (
                r#"{"id":"1","method":"emulation","params":{"space":"s","reset":true,"dpr":1.0}}"#,
                "INVALID_EMULATION",
            ),
            (
                r#"{"id":"1","method":"emulation","params":{"space":"s","dpr":0.1}}"#,
                "INVALID_EMULATION",
            ),
            (
                r#"{"id":"1","method":"emulation","params":{"space":"s","colorScheme":"sepia"}}"#,
                "INVALID_EMULATION",
            ),
            (
                r#"{"id":"1","method":"emulation","params":{"space":"s","reducedMotion":"maybe"}}"#,
                "INVALID_EMULATION",
            ),
        ] {
            let request: Request = serde_json::from_str(json).unwrap();
            assert_eq!(request.command.validate().unwrap_err().code, code, "{json}");
        }
    }
    fn consent_event(index: u64) -> ConsentEvent {
        ConsentEvent {
            timestamp_ms: index,
            action: "reject".into(),
            target: "Reject all".into(),
            target_ref: None,
            target_selector: Some("#reject".into()),
            target_text: Some("Reject all".into()),
            url: "https://example.test/".into(),
            navigation_id: 1,
            result: "clicked".into(),
        }
    }

    #[test]
    fn f55_consent_validation_requires_explicit_target_and_marketing() {
        validate_consent("reject", Some("r1"), None, None, false).unwrap();
        validate_consent("reject", None, Some("#reject"), None, false).unwrap();
        validate_consent("reject", None, None, Some("Reject all"), false).unwrap();
        assert_eq!(
            validate_consent("accept", None, Some("#accept"), None, false)
                .unwrap_err()
                .code,
            "CONSENT_MARKETING_NOT_CONFIRMED"
        );
        validate_consent("accept", None, Some("#accept"), None, true).unwrap();
        for (reference, selector, text) in [
            (None, None, None),
            (Some("r1"), Some("#a"), None),
            (None, Some("#a"), Some("Accept")),
        ] {
            assert_eq!(
                validate_consent("reject", reference, selector, text, false)
                    .unwrap_err()
                    .code,
                "INVALID_CONSENT_TARGET"
            );
        }
        assert_eq!(
            validate_consent("reject", Some("bad"), None, None, false)
                .unwrap_err()
                .code,
            "INVALID_CONSENT_TARGET"
        );
        assert_eq!(
            validate_consent("reject", None, Some(" "), None, false)
                .unwrap_err()
                .code,
            "INVALID_CONSENT_TARGET"
        );
        assert_eq!(
            validate_consent("reject", None, None, Some(" "), false)
                .unwrap_err()
                .code,
            "INVALID_CONSENT_TARGET"
        );
        assert_eq!(
            validate_consent("maybe", None, Some("#a"), None, false)
                .unwrap_err()
                .code,
            "INVALID_CONSENT_TARGET"
        );
    }

    #[test]
    fn f55_consent_events_are_bounded_and_status_is_visible() {
        let mut timeline = ConsentTimeline::default();
        for index in 0..(MAX_CONSENT_EVENTS + 3) {
            timeline.push(consent_event(index as u64));
        }
        assert_eq!(timeline.events().len(), MAX_CONSENT_EVENTS);
        assert_eq!(timeline.dropped(), 3);
        assert_eq!(timeline.events()[0].timestamp_ms, 3);

        let mut state = SpaceState::new(Viewport::default());
        state.consent.push(consent_event(9));
        state.consent.push(consent_event(10));
        let json = state.to_json(0);
        assert_eq!(json["consentEvents"].as_array().unwrap().len(), 2);
        assert_eq!(json["consentEventsDropped"], 0);
        assert_eq!(json["consentEvents"][0]["action"], "reject");
        assert_eq!(json["consentEvents"][0]["url"], "https://example.test/");
    }

    #[test]
    fn f55_consent_command_validation_and_lease() {
        let request: Request = serde_json::from_str(
            r#"{"id":"1","method":"consent","params":{"space":"s","action":"reject","selector":".reject"}}"#,
        )
        .unwrap();
        request.command.validate().unwrap();
        assert!(request.command.requires_lease());
        let request: Request = serde_json::from_str(
            r#"{"id":"1","method":"consent","params":{"space":"s","action":"accept","text":"Accept all","acceptMarketing":true}}"#,
        )
        .unwrap();
        request.command.validate().unwrap();
        for json in [
            r#"{"id":"1","method":"consent","params":{"space":"s","action":"accept","selector":".a"}}"#,
            r#"{"id":"1","method":"consent","params":{"space":"s","action":"reject","selector":".a","text":"A"}}"#,
            r#"{"id":"1","method":"consent","params":{"space":"s","action":"reject"}}"#,
        ] {
            let request: Request = serde_json::from_str(json).unwrap();
            assert_eq!(
                request.command.validate().unwrap_err().code,
                if json.contains("accept") {
                    "CONSENT_MARKETING_NOT_CONFIRMED"
                } else {
                    "INVALID_CONSENT_TARGET"
                },
                "{json}"
            );
        }
    }
    #[test]
    fn f33_metric_normalization_and_validity() {
        let ttfb = Metric::number("ttfb", Some(123.5), "ms", "navigation-timing", "navigation");
        assert!(ttfb.valid);
        assert!(ttfb.available);
        assert_eq!(ttfb.value, Some(json!(123.5)));
        let negative = Metric::number("load", Some(-1.0), "ms", "navigation-timing", "navigation");
        assert!(!negative.valid);
        assert!(negative.reason.as_deref().unwrap().contains("negative"));
        let missing = Metric::number("lcp", None, "ms", "performance-observer", "page");
        assert!(!missing.valid);
        assert!(missing.reason.is_some());

        let inp = unavailable_inp();
        assert_eq!(inp.name, "inp");
        assert_eq!(inp.unit, "ms");
        assert!(!inp.valid);
        assert!(!inp.available);
        assert_eq!(inp.reason.as_deref(), Some("no interaction"));
        assert!(inp.value.is_none());

        let heap = Metric::number(
            "jsHeapUsed",
            Some(1024.0),
            "bytes",
            "performance.memory",
            "environment",
        );
        assert!(heap.valid);
        assert_eq!(heap.source, "performance.memory");
    }

    #[test]
    fn f33_metric_scopes_and_resource_bound() {
        assert_eq!(validate_metric_scope("page").unwrap(), MetricScope::Page);
        assert_eq!(
            validate_metric_scope("resources").unwrap(),
            MetricScope::Resources
        );
        assert_eq!(validate_metric_scope("all").unwrap(), MetricScope::All);
        assert_eq!(
            validate_metric_scope("bogus").unwrap_err().code,
            "INVALID_METRIC_SCOPE"
        );

        let entries: Vec<Value> = (0..5)
            .map(|index| json!({"name":format!("r{index}"),"startTime":index}))
            .collect();
        let (bounded, total, truncated) = bound_resource_entries(entries.clone(), 3);
        assert_eq!(bounded.len(), 3);
        assert_eq!(total, 5);
        assert!(truncated);
        let (all, total, truncated) = bound_resource_entries(entries, 10);
        assert_eq!(all.len(), 5);
        assert_eq!(total, 5);
        assert!(!truncated);
    }

    #[test]
    fn f33_metrics_command_validation() {
        for json in [
            r#"{"id":"1","method":"metrics","params":{"space":"s"}}"#,
            r#"{"id":"1","method":"metrics","params":{"space":"s","scope":"page","limit":50}}"#,
            r#"{"id":"1","method":"metrics","params":{"space":"s","scope":"resources","limit":500,"since":10}}"#,
        ] {
            let request: Request = serde_json::from_str(json).unwrap();
            request.command.validate().unwrap();
            assert!(!request.command.requires_lease());
        }
        for (json, code) in [
            (
                r#"{"id":"1","method":"metrics","params":{"space":"s","scope":"bogus"}}"#,
                "INVALID_METRIC_SCOPE",
            ),
            (
                r#"{"id":"1","method":"metrics","params":{"space":"s","limit":0}}"#,
                "INVALID_ARGUMENT",
            ),
            (
                r#"{"id":"1","method":"metrics","params":{"space":"s","limit":501}}"#,
                "INVALID_ARGUMENT",
            ),
        ] {
            let request: Request = serde_json::from_str(json).unwrap();
            assert_eq!(request.command.validate().unwrap_err().code, code, "{json}");
        }
    }
    #[test]
    fn f34_crux_command_validation() {
        let valid = [
            r#"{"id":"1","method":"crux","params":{"url":"https://example.com/page","formFactor":"DESKTOP","metrics":["largest_contentful_paint"]}}"#,
            r#"{"id":"1","method":"crux","params":{"origin":"https://example.com"}}"#,
            r#"{"id":"1","method":"crux","params":{"url":"http://127.0.0.1:1234/","allowInternal":true}}"#,
        ];
        for json in valid {
            let request: Request = serde_json::from_str(json).unwrap();
            request.command.validate().unwrap();
            assert!(!request.command.requires_lease());
        }
        for (json, code) in [
            (
                r#"{"id":"1","method":"crux","params":{}}"#,
                "INVALID_ARGUMENT",
            ),
            (
                r#"{"id":"1","method":"crux","params":{"url":"http://localhost:3000/"}}"#,
                "CRUX_INTERNAL_URL",
            ),
            (
                r#"{"id":"1","method":"crux","params":{"url":"ftp://example.com/file"}}"#,
                "CRUX_INTERNAL_URL",
            ),
            (
                r#"{"id":"1","method":"crux","params":{"url":"https://example.com/","formFactor":"WATCH"}}"#,
                "INVALID_ARGUMENT",
            ),
        ] {
            let request: Request = serde_json::from_str(json).unwrap();
            assert_eq!(request.command.validate().unwrap_err().code, code, "{json}");
        }
    }
    #[test]
    fn f37_cancel_command_is_control_and_not_lease_gated() {
        let request: Request = serde_json::from_str(
            r#"{"id":"1","method":"cancel","params":{"space":"s","reason":"stop"}}"#,
        )
        .unwrap();
        request.command.validate().unwrap();
        assert!(!request.command.requires_lease());
        assert_eq!(request.command.lease_token(), None);
        let global: Request =
            serde_json::from_str(r#"{"id":"1","method":"cancel","params":{}}"#).unwrap();
        global.command.validate().unwrap();
        assert!(!global.command.requires_lease());
        let empty: Request =
            serde_json::from_str(r#"{"id":"1","method":"cancel","params":{"space":""}}"#).unwrap();
        assert_eq!(
            empty.command.validate().unwrap_err().code,
            "INVALID_ARGUMENT"
        );
    }
}
