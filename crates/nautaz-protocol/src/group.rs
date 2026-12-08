//! Spec 043-A (R01–R02): responsive review groups.
//!
//! Pure logic only: viewport presets (mobile, tablet, desktop), the `group` command and its
//! validation, the capacity check against the daemon's space limit, the group registry
//! (members, leader, per-group generation) and the two synchronizers:
//!
//! - **Scroll**: a member that moved is the source of the poll (the leader wins a tie; one
//!   source per poll = only the latest event per frame). Every other member gets a
//!   [`ScrollApply`] with the logical anchor (a unique `id` and its offset from the top of
//!   the viewport) and the fallback fraction `top / max(1, scrollHeight - clientHeight)`.
//!   An applied position is recorded as the target's baseline and as a pending echo, so it
//!   never bounces back to the source. A sample whose navigation changed since the last
//!   one, or an apply whose target navigated or whose group changed, is discarded.
//! - **Navigation**: a member that committed a new allowed URL (HTTP(S)) is repeated in the
//!   other members; members the synchronizer just navigated stay quiet for a while so a
//!   redirect cannot ping-pong between viewports.
//!
//! The runtime (`HostEngine`) owns a [`GroupRegistry`], executes the applies through the
//! engine and reports per-member results.

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const GROUP_MIN_MEMBERS: usize = 2;
pub const GROUP_MAX_MEMBERS: usize = 4;
/// The editable presets, in their display order.
pub const PRESET_IDS: [&str; 3] = ["mobile", "tablet", "desktop"];
pub const GROUP_ACTIONS: [&str; 10] = [
    "create",
    "list",
    "status",
    "update",
    "sync",
    "navigate",
    "dissolve",
    "presets",
    "setPreset",
    "resetPresets",
];
/// The `group` actions over MCP: the lifecycle and reads through `workspace`, the changes
/// to a running group through `act`. `setPreset`/`resetPresets` edit the user's saved
/// presets and stay with the CLI, the socket and the window.
pub const GROUP_MCP_WORKSPACE: [&str; 5] = ["create", "list", "status", "dissolve", "presets"];
pub const GROUP_MCP_ACT: [&str; 3] = ["navigate", "sync", "update"];
pub const MAX_GROUP_NAME_CHARS: usize = 60;
pub const MAX_PRESET_LABEL_CHARS: usize = 40;
/// A sample that moved less than this (CSS px) is not a scroll.
pub const SCROLL_MOVE_EPSILON: f64 = 1.0;
/// An applied position read back within this distance is our own echo.
pub const SCROLL_ECHO_TOLERANCE: f64 = 2.0;
/// How long a member the navigation synchronizer navigated stays quiet (redirects, JS
/// redirects and the commit itself are part of that navigation).
pub const NAVIGATION_QUIET_MS: u64 = 5_000;
/// How often the host samples the members of a synced group.
pub const GROUP_SYNC_POLL_MS: u64 = 100;
/// Ids that look generated (4+ digits in a row) are not used as anchors.
pub const ANCHOR_MAX_ID_CHARS: usize = 120;

/// One editable viewport preset: CSS size, device pixel ratio and touch emulation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ViewportPreset {
    pub width: u32,
    pub height: u32,
    pub dpr: f64,
    pub touch: bool,
}

impl ViewportPreset {
    pub fn validate(&self) -> Result<(), CommandError> {
        Viewport {
            width: self.width,
            height: self.height,
        }
        .validate()
        .map_err(|message| CommandError::invalid_argument(format!("preset: {message}")))?;
        if !self.dpr.is_finite() || !(0.5..=4.0).contains(&self.dpr) {
            return Err(CommandError::invalid_argument(
                "preset: dpr must be finite and in 0.5..=4.0",
            ));
        }
        Ok(())
    }

    pub fn viewport(&self) -> Viewport {
        Viewport {
            width: self.width,
            height: self.height,
        }
    }
}

/// The built-in value of a preset id.
pub fn default_preset(id: &str) -> Option<ViewportPreset> {
    let (width, height, dpr, touch) = match id {
        "mobile" => (390, 844, 3.0, true),
        "tablet" => (820, 1180, 2.0, true),
        "desktop" => (1440, 900, 1.0, false),
        _ => return None,
    };
    Some(ViewportPreset {
        width,
        height,
        dpr,
        touch,
    })
}

fn require_preset_id(id: &str) -> Result<(), CommandError> {
    if PRESET_IDS.contains(&id) {
        Ok(())
    } else {
        Err(CommandError::invalid_argument(format!(
            "unknown preset {id:?}: use {}",
            PRESET_IDS.join(", ")
        )))
    }
}

/// The three editable presets. Saved values override the defaults; anything invalid in a
/// saved file falls back to the default of that id.
#[derive(Debug, Clone, PartialEq)]
pub struct PresetSet {
    saved: BTreeMap<String, ViewportPreset>,
}

impl Default for PresetSet {
    fn default() -> Self {
        Self::from_saved(BTreeMap::new())
    }
}

impl PresetSet {
    pub fn from_saved(saved: BTreeMap<String, ViewportPreset>) -> Self {
        let saved = saved
            .into_iter()
            .filter(|(id, preset)| {
                default_preset(id).is_some_and(|default| default != *preset)
                    && preset.validate().is_ok()
            })
            .collect();
        Self { saved }
    }

    /// Effective value of `id` (`None` for an unknown id).
    pub fn get(&self, id: &str) -> Option<ViewportPreset> {
        self.saved.get(id).copied().or_else(|| default_preset(id))
    }

    /// Saved overrides only (what goes to disk).
    pub fn saved(&self) -> &BTreeMap<String, ViewportPreset> {
        &self.saved
    }

    /// Replace one preset. Unknown ids and invalid values are refused; a value equal to the
    /// default drops the override.
    pub fn set(&mut self, id: &str, preset: ViewportPreset) -> Result<(), CommandError> {
        require_preset_id(id)?;
        preset.validate()?;
        if default_preset(id) == Some(preset) {
            self.saved.remove(id);
        } else {
            self.saved.insert(id.to_string(), preset);
        }
        Ok(())
    }

    /// Back to the defaults (all of them when `ids` is empty).
    pub fn reset(&mut self, ids: &[String]) -> Result<(), CommandError> {
        for id in ids {
            require_preset_id(id)?;
        }
        if ids.is_empty() {
            self.saved.clear();
        } else {
            for id in ids {
                self.saved.remove(id);
            }
        }
        Ok(())
    }

    pub fn view(&self) -> Value {
        json!(
            PRESET_IDS
                .iter()
                .map(|id| {
                    let preset = self.get(id);
                    json!({"id": id, "preset": preset, "saved": self.saved.contains_key(*id), "default": default_preset(id)})
                })
                .collect::<Vec<_>>()
        )
    }
}

/// A member in `group create`: a preset id or an inline viewport.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PresetRef {
    Named(String),
    Inline(InlinePreset),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InlinePreset {
    #[serde(default)]
    pub label: Option<String>,
    pub width: u32,
    pub height: u32,
    #[serde(default = "default_dpr")]
    pub dpr: f64,
    #[serde(default)]
    pub touch: bool,
}

fn default_dpr() -> f64 {
    1.0
}

/// A preset as it goes into a group: its id (named presets), a label and the values.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberSpec {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    pub label: String,
    #[serde(flatten)]
    pub values: ViewportPreset,
}

/// Resolve the members of `group create`: 2–4 presets, each valid, no viewport twice.
pub fn resolve_members(
    refs: &[PresetRef],
    presets: &PresetSet,
) -> Result<Vec<MemberSpec>, CommandError> {
    if !(GROUP_MIN_MEMBERS..=GROUP_MAX_MEMBERS).contains(&refs.len()) {
        return Err(CommandError::invalid_argument(format!(
            "a review group has {GROUP_MIN_MEMBERS} to {GROUP_MAX_MEMBERS} presets, got {}",
            refs.len()
        )));
    }
    let mut members: Vec<MemberSpec> = Vec::with_capacity(refs.len());
    for reference in refs {
        let member = match reference {
            PresetRef::Named(id) => {
                require_preset_id(id)?;
                let values = presets.get(id).ok_or_else(|| {
                    CommandError::invalid_argument(format!("unknown preset {id:?}"))
                })?;
                MemberSpec {
                    preset: Some(id.clone()),
                    label: id.clone(),
                    values,
                }
            }
            PresetRef::Inline(inline) => {
                let values = ViewportPreset {
                    width: inline.width,
                    height: inline.height,
                    dpr: inline.dpr,
                    touch: inline.touch,
                };
                values.validate()?;
                let label = match &inline.label {
                    Some(label) => {
                        let label = label.trim();
                        if label.is_empty() || label.chars().count() > MAX_PRESET_LABEL_CHARS {
                            return Err(CommandError::invalid_argument(format!(
                                "preset label must be 1..={MAX_PRESET_LABEL_CHARS} characters"
                            )));
                        }
                        label.to_string()
                    }
                    None => format!("{}×{}", inline.width, inline.height),
                };
                MemberSpec {
                    preset: None,
                    label,
                    values,
                }
            }
        };
        if let Some(twin) = members.iter().find(|m| m.values == member.values) {
            return Err(CommandError::invalid_argument(format!(
                "{:?} and {:?} are the same viewport: a review group compares different ones",
                twin.label, member.label
            )));
        }
        members.push(member);
    }
    Ok(members)
}

/// Spec 043 R01: refuse a group that does not fit **before** creating any space, saying how
/// many members fit. `open` counts live (and closing) spaces.
pub fn check_group_capacity(open: usize, needed: usize, max: usize) -> Result<(), CommandError> {
    let free = max.saturating_sub(open);
    if needed <= free {
        return Ok(());
    }
    let fits = if free >= GROUP_MIN_MEMBERS { free } else { 0 };
    let close_to_fit = needed - free;
    let advice = if fits > 0 {
        format!("create a group of {fits} or close {close_to_fit} space(s)")
    } else {
        format!("no group fits; close {close_to_fit} space(s)")
    };
    let message = format!(
        "a group of {needed} needs {needed} free spaces but only {free} of {max} are free \
         ({open} open): {advice}"
    );
    Err(
        CommandError::new("SPACE_LIMIT", message).with_details(json!({
            "needed": needed,
            "free": free,
            "open": open,
            "max": max,
            "fits": fits,
            "closeToFit": close_to_fit,
        })),
    )
}

/// Wire parameters of `group`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GroupQuery {
    pub action: String,
    #[serde(default)]
    pub group: Option<String>,
    /// `create`: 2–4 presets (`"mobile"`, `"tablet"`, `"desktop"` or `{width,height,dpr,touch}`).
    #[serde(default)]
    pub presets: Option<Vec<PresetRef>>,
    /// `create` (optional first page) and `navigate`.
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    /// `update`: the new leader.
    #[serde(default)]
    pub leader: Option<String>,
    /// `create`/`sync`: vertical scroll sync.
    #[serde(default)]
    pub scroll: Option<bool>,
    /// `create`/`sync`: URL navigation sync.
    #[serde(default)]
    pub navigation: Option<bool>,
    /// `navigate`: lease token per member space.
    #[serde(default)]
    pub leases: Option<BTreeMap<String, String>>,
    /// `dissolve`: also close the member spaces.
    #[serde(default)]
    pub close: bool,
    /// `setPreset`: preset id.
    #[serde(default)]
    pub id: Option<String>,
    /// `setPreset`: the new values.
    #[serde(default)]
    pub preset: Option<ViewportPreset>,
    /// `resetPresets`: ids to reset (all when absent).
    #[serde(default)]
    pub ids: Option<Vec<String>>,
}

/// Typed `group` request.
#[derive(Debug, Clone, PartialEq)]
pub enum GroupRequest {
    Create {
        presets: Vec<PresetRef>,
        url: Option<String>,
        name: Option<String>,
        sync: SyncSettings,
    },
    List,
    Status {
        group: String,
    },
    Update {
        group: String,
        leader: Option<String>,
        name: Option<String>,
    },
    Sync {
        group: String,
        scroll: Option<bool>,
        navigation: Option<bool>,
    },
    Navigate {
        group: String,
        url: String,
        leases: BTreeMap<String, String>,
    },
    Dissolve {
        group: String,
        close: bool,
    },
    Presets,
    SetPreset {
        id: String,
        preset: ViewportPreset,
    },
    ResetPresets {
        ids: Vec<String>,
    },
}

impl GroupQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        self.parse().map(|_| ())
    }

    pub fn parse(&self) -> Result<GroupRequest, CommandError> {
        let action = self.action.as_str();
        if !GROUP_ACTIONS.contains(&action) {
            return Err(CommandError::invalid_argument(format!(
                "group action must be one of {}",
                GROUP_ACTIONS.join(", ")
            )));
        }
        // Fields that belong to another action are refused, never ignored.
        let allowed: &[&str] = match action {
            "create" => &["presets", "url", "name", "scroll", "navigation"],
            "list" | "presets" => &[],
            "status" => &["group"],
            "update" => &["group", "leader", "name"],
            "sync" => &["group", "scroll", "navigation"],
            "navigate" => &["group", "url", "leases"],
            "dissolve" => &["group", "close"],
            "setPreset" => &["id", "preset"],
            _ => &["ids"],
        };
        let present = [
            ("group", self.group.is_some()),
            ("presets", self.presets.is_some()),
            ("url", self.url.is_some()),
            ("name", self.name.is_some()),
            ("leader", self.leader.is_some()),
            ("scroll", self.scroll.is_some()),
            ("navigation", self.navigation.is_some()),
            ("leases", self.leases.is_some()),
            ("close", self.close),
            ("id", self.id.is_some()),
            ("preset", self.preset.is_some()),
            ("ids", self.ids.is_some()),
        ];
        if let Some((field, _)) = present
            .iter()
            .find(|(field, set)| *set && !allowed.contains(field))
        {
            return Err(CommandError::invalid_argument(format!(
                "group {action} does not take {field:?}"
            )));
        }
        let group = || -> Result<String, CommandError> {
            match self.group.as_deref().map(str::trim) {
                Some(group) if !group.is_empty() => Ok(group.to_string()),
                _ => Err(CommandError::invalid_argument(format!(
                    "group {action} needs \"group\""
                ))),
            }
        };
        let name = |value: &Option<String>| -> Result<Option<String>, CommandError> {
            value
                .as_deref()
                .map(|name| {
                    let name = name.trim();
                    if name.is_empty() || name.chars().count() > MAX_GROUP_NAME_CHARS {
                        Err(CommandError::invalid_argument(format!(
                            "group name must be 1..={MAX_GROUP_NAME_CHARS} characters"
                        )))
                    } else {
                        Ok(name.to_string())
                    }
                })
                .transpose()
        };
        Ok(match action {
            "create" => {
                let presets = self.presets.clone().ok_or_else(|| {
                    CommandError::invalid_argument(
                        "group create needs \"presets\": 2–4 of mobile, tablet, desktop or {width,height,dpr,touch}",
                    )
                })?;
                // Composition is checked against the defaults here; the host resolves it
                // again with the saved presets before creating anything.
                resolve_members(&presets, &PresetSet::default())?;
                if let Some(url) = &self.url {
                    navigation_url(url)?;
                }
                GroupRequest::Create {
                    presets,
                    url: self.url.clone(),
                    name: name(&self.name)?,
                    sync: SyncSettings {
                        scroll: self.scroll.unwrap_or(false),
                        navigation: self.navigation.unwrap_or(false),
                    },
                }
            }
            "list" => GroupRequest::List,
            "presets" => GroupRequest::Presets,
            "status" => GroupRequest::Status { group: group()? },
            "update" => {
                if self.leader.is_none() && self.name.is_none() {
                    return Err(CommandError::invalid_argument(
                        "group update needs \"leader\" or \"name\"",
                    ));
                }
                GroupRequest::Update {
                    group: group()?,
                    leader: self.leader.clone(),
                    name: name(&self.name)?,
                }
            }
            "sync" => {
                if self.scroll.is_none() && self.navigation.is_none() {
                    return Err(CommandError::invalid_argument(
                        "group sync needs \"scroll\" and/or \"navigation\" (true or false)",
                    ));
                }
                GroupRequest::Sync {
                    group: group()?,
                    scroll: self.scroll,
                    navigation: self.navigation,
                }
            }
            "navigate" => {
                let url = self.url.clone().ok_or_else(|| {
                    CommandError::invalid_argument("group navigate needs \"url\"")
                })?;
                navigation_url(&url)?;
                GroupRequest::Navigate {
                    group: group()?,
                    url,
                    leases: self.leases.clone().unwrap_or_default(),
                }
            }
            "dissolve" => GroupRequest::Dissolve {
                group: group()?,
                close: self.close,
            },
            "setPreset" => {
                let id = self.id.clone().ok_or_else(|| {
                    CommandError::invalid_argument("group setPreset needs \"id\"")
                })?;
                require_preset_id(&id)?;
                let preset = self.preset.ok_or_else(|| {
                    CommandError::invalid_argument(
                        "group setPreset needs \"preset\": {width,height,dpr,touch}",
                    )
                })?;
                preset.validate()?;
                GroupRequest::SetPreset { id, preset }
            }
            _ => {
                let ids = self.ids.clone().unwrap_or_default();
                for id in &ids {
                    require_preset_id(id)?;
                }
                GroupRequest::ResetPresets { ids }
            }
        })
    }
}

/// Which synchronizers are on. Both off = independent mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncSettings {
    pub scroll: bool,
    pub navigation: bool,
}

impl SyncSettings {
    pub fn mode(&self) -> &'static str {
        if self.scroll || self.navigation {
            "synced"
        } else {
            "independent"
        }
    }
}

/// Smallest share of the viewport an inner scroll container must cover to be the page's
/// main scroller (an SPA shell: `body` does not scroll, a `main` with `overflow:auto` does).
pub const DOMINANT_SCROLLER_FRACTION: f64 = 0.5;

/// One ancestor of the element at the viewport center that can scroll vertically
/// (`overflow-y` auto/scroll/overlay), as the sample probe reads it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrollCandidate {
    pub scroll_height: f64,
    pub client_height: f64,
    /// Share of the viewport area its visible box covers, 0–1.
    pub visible: f64,
}

/// The scroller to sync: `None` = the document (whenever the document itself can scroll),
/// else the index of the dominant inner container: the candidate with a scroll range that
/// covers the largest share of the viewport (at least [`DOMINANT_SCROLLER_FRACTION`]); the
/// outermost wins a tie. No dominant container = the document (nothing to sync).
pub fn pick_scroll_container(
    document_scroll_height: f64,
    document_client_height: f64,
    candidates: &[ScrollCandidate],
) -> Option<usize> {
    if document_scroll_height - document_client_height > 1.0 {
        return None;
    }
    let mut best: Option<(usize, f64)> = None;
    for (index, candidate) in candidates.iter().enumerate() {
        let scrolls = candidate.scroll_height - candidate.client_height > 1.0;
        let visible = if candidate.visible.is_finite() {
            candidate.visible
        } else {
            0.0
        };
        if !scrolls || visible < DOMINANT_SCROLLER_FRACTION {
            continue;
        }
        if best.is_none_or(|(_, share)| visible >= share) {
            best = Some((index, visible));
        }
    }
    best.map(|(index, _)| index)
}

/// A logical scroll anchor: a unique element and its top relative to the viewport (CSS px).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrollAnchor {
    pub selector: String,
    pub offset: f64,
}

/// One scroll reading of a member's top document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrollSample {
    pub navigation_id: u64,
    pub top: f64,
    pub scroll_height: f64,
    pub client_height: f64,
    #[serde(default)]
    pub anchor: Option<ScrollAnchor>,
}

/// What the host must do on one target to follow the source.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrollApply {
    pub group: String,
    pub source: String,
    pub target: String,
    /// The target's navigation when the decision was taken.
    pub navigation_id: u64,
    pub group_generation: u64,
    pub anchor: Option<ScrollAnchor>,
    pub fraction: f64,
}

/// Why a sample or an apply was dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ScrollDiscard {
    /// The member's navigation changed (its scroll reset is not a user scroll).
    NavigationChanged,
    /// The group changed (members, leader or sync) after the decision.
    GroupChanged,
}

/// How a target position was computed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ScrollMethod {
    Anchor,
    Fraction,
}

/// `scrollTop / max(1, scrollHeight - clientHeight)`, clamped to [0, 1].
pub fn scroll_fraction(top: f64, scroll_height: f64, client_height: f64) -> f64 {
    let range = (scroll_height - client_height).max(1.0);
    let fraction = top / range;
    if fraction.is_nan() {
        0.0
    } else {
        fraction.clamp(0.0, 1.0)
    }
}

/// The target's new top: the anchor's document top minus the source offset when the
/// anchor exists once in the target, else the fraction of the target's range. Clamped to
/// `[0, scrollHeight - clientHeight]`.
pub fn scroll_target_top(
    anchor_document_top: Option<f64>,
    anchor: Option<&ScrollAnchor>,
    fraction: f64,
    scroll_height: f64,
    client_height: f64,
) -> (f64, ScrollMethod) {
    let range = (scroll_height - client_height).max(0.0);
    let clamp = |top: f64| top.clamp(0.0, range);
    if let (Some(top), Some(anchor)) = (anchor_document_top, anchor)
        && top.is_finite()
        && anchor.offset.is_finite()
    {
        return (clamp(top - anchor.offset), ScrollMethod::Anchor);
    }
    let fraction = if fraction.is_nan() {
        0.0
    } else {
        fraction.clamp(0.0, 1.0)
    };
    (clamp(fraction * range), ScrollMethod::Fraction)
}

impl ScrollApply {
    /// The last check before scrolling the target: it must still be on the same navigation
    /// and the group on the same generation.
    pub fn check(
        &self,
        target_navigation_id: u64,
        group_generation: u64,
    ) -> Result<(), ScrollDiscard> {
        if group_generation != self.group_generation {
            Err(ScrollDiscard::GroupChanged)
        } else if target_navigation_id != self.navigation_id {
            Err(ScrollDiscard::NavigationChanged)
        } else {
            Ok(())
        }
    }
}

/// A navigation to repeat in the other members.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NavigationPropagation {
    pub group: String,
    pub source: String,
    pub url: String,
    pub targets: Vec<String>,
}

/// One member of a review group.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupMember {
    pub space: String,
    #[serde(flatten)]
    pub spec: MemberSpec,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct MemberScroll {
    navigation_id: u64,
    top: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrollStats {
    pub applied: u64,
    pub anchor: u64,
    pub fraction: u64,
    pub echoes_suppressed: u64,
    pub discarded_navigation: u64,
    pub discarded_group: u64,
    pub skipped_leased: u64,
    pub failed: u64,
    pub last_source: Option<String>,
    pub last_method: Option<ScrollMethod>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NavigationStats {
    pub propagated: u64,
    pub succeeded: u64,
    pub failed: u64,
    pub suppressed: u64,
    pub last_source: Option<String>,
}

/// A review group: 2–4 spaces, one leader ("conductor") and a generation that changes with
/// every change of members, leader or sync settings.
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewGroup {
    pub id: String,
    pub name: String,
    pub members: Vec<GroupMember>,
    pub leader: String,
    pub generation: u64,
    pub sync: SyncSettings,
    scroll: BTreeMap<String, MemberScroll>,
    echoes: BTreeMap<String, f64>,
    navigation: BTreeMap<String, (u64, String)>,
    quiet_until: BTreeMap<String, u64>,
    pub scroll_stats: ScrollStats,
    pub navigation_stats: NavigationStats,
}

/// What happened to the group when one of its spaces went away.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MembershipChange {
    pub group: String,
    /// The new leader when the removed space was the leader.
    pub promoted: Option<String>,
    /// Fewer than two members left: the group is gone (the last space stays open).
    pub dissolved: bool,
}

/// Outcome of one scroll poll.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScrollDecision {
    pub source: Option<String>,
    pub applies: Vec<ScrollApply>,
    pub discarded: Vec<(String, ScrollDiscard)>,
}

impl ReviewGroup {
    pub fn is_member(&self, space: &str) -> bool {
        self.members.iter().any(|member| member.space == space)
    }

    pub fn spaces(&self) -> Vec<String> {
        self.members.iter().map(|m| m.space.clone()).collect()
    }

    /// Feed one poll of samples (members that could not be read are left out).
    pub fn observe_scroll(&mut self, samples: &[(String, ScrollSample)]) -> ScrollDecision {
        let mut decision = ScrollDecision::default();
        if !self.sync.scroll {
            return decision;
        }
        let mut moved: Vec<&String> = Vec::new();
        for (space, sample) in samples {
            if !self.is_member(space) {
                continue;
            }
            let current = MemberScroll {
                navigation_id: sample.navigation_id,
                top: sample.top,
            };
            let Some(previous) = self.scroll.insert(space.clone(), current) else {
                continue;
            };
            if previous.navigation_id != sample.navigation_id {
                // A navigation resets the scroll: never a user scroll, never propagated.
                self.echoes.remove(space);
                self.scroll_stats.discarded_navigation += 1;
                decision
                    .discarded
                    .push((space.clone(), ScrollDiscard::NavigationChanged));
                continue;
            }
            if let Some(expected) = self.echoes.remove(space)
                && (sample.top - expected).abs() <= SCROLL_ECHO_TOLERANCE
            {
                // The position we applied, read back: provenance says it is not an input.
                self.scroll_stats.echoes_suppressed += 1;
                continue;
            }
            if (sample.top - previous.top).abs() > SCROLL_MOVE_EPSILON {
                moved.push(space);
            }
        }
        // One source per poll: the leader when it moved, else the first member in order.
        let source = if moved.iter().any(|space| **space == self.leader) {
            Some(self.leader.clone())
        } else {
            self.members
                .iter()
                .find(|member| moved.contains(&&member.space))
                .map(|member| member.space.clone())
        };
        let Some(source) = source else {
            return decision;
        };
        let Some((_, sample)) = samples.iter().find(|(space, _)| *space == source) else {
            return decision;
        };
        let fraction = scroll_fraction(sample.top, sample.scroll_height, sample.client_height);
        for member in &self.members {
            if member.space == source {
                continue;
            }
            let Some(baseline) = self.scroll.get(&member.space) else {
                continue;
            };
            decision.applies.push(ScrollApply {
                group: self.id.clone(),
                source: source.clone(),
                target: member.space.clone(),
                navigation_id: baseline.navigation_id,
                group_generation: self.generation,
                anchor: sample.anchor.clone(),
                fraction,
            });
        }
        decision.source = Some(source);
        decision
    }

    /// Record the position an apply produced on `target`: it becomes the target's baseline
    /// and a pending echo, so the next sample does not bounce back to the source.
    pub fn record_applied(&mut self, apply: &ScrollApply, top_after: f64, method: ScrollMethod) {
        if apply.group_generation != self.generation || !self.is_member(&apply.target) {
            return;
        }
        self.scroll.insert(
            apply.target.clone(),
            MemberScroll {
                navigation_id: apply.navigation_id,
                top: top_after,
            },
        );
        self.echoes.insert(apply.target.clone(), top_after);
        self.scroll_stats.applied += 1;
        match method {
            ScrollMethod::Anchor => self.scroll_stats.anchor += 1,
            ScrollMethod::Fraction => self.scroll_stats.fraction += 1,
        }
        self.scroll_stats.last_source = Some(apply.source.clone());
        self.scroll_stats.last_method = Some(method);
    }

    /// Feed one poll of committed top-level URLs (`(space, navigationId, url)`).
    pub fn observe_navigation(
        &mut self,
        samples: &[(String, u64, String)],
        now_ms: u64,
    ) -> Option<NavigationPropagation> {
        if !self.sync.navigation {
            // Keep the baselines fresh so turning sync on does not replay old navigations.
            for (space, navigation_id, url) in samples {
                self.navigation
                    .insert(space.clone(), (*navigation_id, url.clone()));
            }
            return None;
        }
        let mut changed: Vec<(&String, &String)> = Vec::new();
        for (space, navigation_id, url) in samples {
            if !self.is_member(space) {
                continue;
            }
            let previous = self
                .navigation
                .insert(space.clone(), (*navigation_id, url.clone()));
            let Some((previous_id, previous_url)) = previous else {
                continue;
            };
            if previous_id == *navigation_id && previous_url == *url {
                continue;
            }
            if self
                .quiet_until
                .get(space)
                .is_some_and(|until| now_ms < *until)
            {
                // Part of a navigation we started (commit, redirects): not a new input.
                self.navigation_stats.suppressed += 1;
                continue;
            }
            if previous_url != *url && navigation_url_allowed(url) {
                changed.push((space, url));
            }
        }
        let (source, url) = changed
            .iter()
            .find(|(space, _)| **space == self.leader)
            .or_else(|| changed.first())
            .map(|(space, url)| ((*space).clone(), (*url).clone()))?;
        let targets: Vec<String> = self
            .members
            .iter()
            .filter(|member| member.space != source)
            .filter(|member| {
                self.navigation
                    .get(&member.space)
                    .is_none_or(|(_, current)| *current != url)
            })
            .map(|member| member.space.clone())
            .collect();
        if targets.is_empty() {
            return None;
        }
        self.navigation_stats.propagated += 1;
        self.navigation_stats.last_source = Some(source.clone());
        Some(NavigationPropagation {
            group: self.id.clone(),
            source,
            url,
            targets,
        })
    }

    /// The synchronizer (or `group navigate`) navigated `space`: keep it quiet for a while.
    pub fn note_navigated(&mut self, space: &str, now_ms: u64) {
        self.quiet_until.insert(
            space.to_string(),
            now_ms.saturating_add(NAVIGATION_QUIET_MS),
        );
    }

    /// End the quiet window of `space` early: the navigation it was waiting for did not
    /// happen (a lease refused it, the URL failed validation…).
    pub fn release_quiet(&mut self, space: &str) {
        self.quiet_until.remove(space);
    }

    fn bump(&mut self) {
        self.generation += 1;
        self.scroll.clear();
        self.echoes.clear();
    }

    pub fn view(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "leader": self.leader,
            "generation": self.generation,
            "members": self.members.iter().map(|member| {
                let mut value = json!(member);
                value["leader"] = json!(member.space == self.leader);
                value
            }).collect::<Vec<_>>(),
            "sync": {"scroll": self.sync.scroll, "navigation": self.sync.navigation, "mode": self.sync.mode()},
            "stats": {"scroll": self.scroll_stats, "navigation": self.navigation_stats},
        })
    }
}

/// Every review group of the process.
#[derive(Debug, Clone, Default)]
pub struct GroupRegistry {
    groups: Vec<ReviewGroup>,
    next_id: u64,
}

impl GroupRegistry {
    pub fn groups(&self) -> &[ReviewGroup] {
        &self.groups
    }

    pub fn groups_mut(&mut self) -> &mut [ReviewGroup] {
        &mut self.groups
    }

    pub fn get(&self, id: &str) -> Option<&ReviewGroup> {
        self.groups.iter().find(|group| group.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut ReviewGroup> {
        self.groups.iter_mut().find(|group| group.id == id)
    }

    /// The group `space` belongs to.
    pub fn group_of(&self, space: &str) -> Option<&ReviewGroup> {
        self.groups.iter().find(|group| group.is_member(space))
    }

    pub fn any_sync(&self) -> bool {
        self.groups
            .iter()
            .any(|group| group.sync.scroll || group.sync.navigation)
    }

    /// Register a group over already created spaces (the first one leads).
    pub fn create(
        &mut self,
        members: Vec<GroupMember>,
        name: Option<String>,
        sync: SyncSettings,
    ) -> Result<&ReviewGroup, CommandError> {
        if !(GROUP_MIN_MEMBERS..=GROUP_MAX_MEMBERS).contains(&members.len()) {
            return Err(CommandError::invalid_argument(format!(
                "a review group has {GROUP_MIN_MEMBERS} to {GROUP_MAX_MEMBERS} members"
            )));
        }
        for member in &members {
            if let Some(group) = self.group_of(&member.space) {
                return Err(CommandError::invalid_argument(format!(
                    "space {} already belongs to group {}",
                    member.space, group.id
                )));
            }
        }
        self.next_id += 1;
        let id = format!("g{}", self.next_id);
        let name = name.unwrap_or_else(|| {
            members
                .iter()
                .map(|member| member.spec.label.as_str())
                .collect::<Vec<_>>()
                .join(" · ")
        });
        let leader = members[0].space.clone();
        self.groups.push(ReviewGroup {
            id,
            name,
            members,
            leader,
            generation: 1,
            sync,
            scroll: BTreeMap::new(),
            echoes: BTreeMap::new(),
            navigation: BTreeMap::new(),
            quiet_until: BTreeMap::new(),
            scroll_stats: ScrollStats::default(),
            navigation_stats: NavigationStats::default(),
        });
        Ok(self.groups.last().expect("just pushed"))
    }

    fn require(&mut self, group: &str) -> Result<&mut ReviewGroup, CommandError> {
        self.get_mut(group).ok_or_else(|| unknown_group(group))
    }

    pub fn set_leader(&mut self, group: &str, leader: &str) -> Result<(), CommandError> {
        let entry = self.require(group)?;
        if !entry.is_member(leader) {
            return Err(CommandError::invalid_argument(format!(
                "space {leader} is not a member of group {group}"
            )));
        }
        if entry.leader != leader {
            entry.leader = leader.to_string();
            entry.bump();
        }
        Ok(())
    }

    pub fn set_name(&mut self, group: &str, name: &str) -> Result<(), CommandError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > MAX_GROUP_NAME_CHARS {
            return Err(CommandError::invalid_argument(format!(
                "group name must be 1..={MAX_GROUP_NAME_CHARS} characters"
            )));
        }
        self.require(group)?.name = name.to_string();
        Ok(())
    }

    pub fn set_sync(
        &mut self,
        group: &str,
        scroll: Option<bool>,
        navigation: Option<bool>,
    ) -> Result<(), CommandError> {
        let entry = self.require(group)?;
        let next = SyncSettings {
            scroll: scroll.unwrap_or(entry.sync.scroll),
            navigation: navigation.unwrap_or(entry.sync.navigation),
        };
        if next != entry.sync {
            entry.sync = next;
            entry.bump();
            entry.navigation.clear();
            entry.quiet_until.clear();
        }
        Ok(())
    }

    /// Remove the group; its spaces stay open as independent spaces.
    pub fn dissolve(&mut self, group: &str) -> Result<ReviewGroup, CommandError> {
        let index = self
            .groups
            .iter()
            .position(|entry| entry.id == group)
            .ok_or_else(|| unknown_group(group))?;
        Ok(self.groups.remove(index))
    }

    /// A space closed (or vanished): drop it from its group, promoting the next member when
    /// it led, and dissolving the group when fewer than two members remain.
    pub fn remove_space(&mut self, space: &str) -> Option<MembershipChange> {
        let index = self
            .groups
            .iter()
            .position(|group| group.is_member(space))?;
        let group = &mut self.groups[index];
        let position = group.members.iter().position(|m| m.space == space)?;
        group.members.remove(position);
        group.scroll.remove(space);
        group.echoes.remove(space);
        group.navigation.remove(space);
        group.quiet_until.remove(space);
        let mut promoted = None;
        if group.leader == space && !group.members.is_empty() {
            // The member that followed the leader, wrapping to the start.
            let next = position % group.members.len();
            group.leader = group.members[next].space.clone();
            promoted = Some(group.leader.clone());
        }
        group.bump();
        let id = group.id.clone();
        let dissolved = group.members.len() < GROUP_MIN_MEMBERS;
        if dissolved {
            self.groups.remove(index);
            promoted = None;
        }
        Some(MembershipChange {
            group: id,
            promoted,
            dissolved,
        })
    }
}

fn unknown_group(group: &str) -> CommandError {
    CommandError::new("UNKNOWN_GROUP", format!("unknown group {group:?}"))
}

/// Only plain web navigations are repeated (the same rule as `navigate`).
fn navigation_url_allowed(url: &str) -> bool {
    validate_navigation_url(url).is_ok()
}

/// `group` URLs: the `navigate` rule, reported as an invalid argument.
fn navigation_url(url: &str) -> Result<(), CommandError> {
    validate_navigation_url(url)
        .map_err(|error| CommandError::invalid_argument(format!("url: {}", error.message)))
}

/// `capabilities.group`.
pub fn group_capability() -> Value {
    json!({
        "actions": GROUP_ACTIONS,
        "minMembers": GROUP_MIN_MEMBERS,
        "maxMembers": GROUP_MAX_MEMBERS,
        "presets": PRESET_IDS,
        "sync": ["scroll", "navigation"],
        "scroll": {"scope": "top-document", "axis": "vertical", "anchor": "unique id + offset from the viewport top", "fallback": "fraction", "pollMs": GROUP_SYNC_POLL_MS},
        "navigation": {"schemes": ["http", "https"], "quietMs": NAVIGATION_QUIET_MS, "leases": "per member"},
        "leader": "first member; promoted in order when it closes; fewer than 2 members dissolves",
        "mcp": {"workspace": GROUP_MCP_WORKSPACE, "act": GROUP_MCP_ACT},
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(value: Value) -> GroupQuery {
        serde_json::from_value(value).unwrap()
    }

    fn named(ids: &[&str]) -> Vec<PresetRef> {
        ids.iter()
            .map(|id| PresetRef::Named(id.to_string()))
            .collect()
    }

    fn members(spaces: &[&str]) -> Vec<GroupMember> {
        let presets = PresetSet::default();
        spaces
            .iter()
            .zip(PRESET_IDS.iter().cycle())
            .map(|(space, id)| GroupMember {
                space: space.to_string(),
                spec: MemberSpec {
                    preset: Some(id.to_string()),
                    label: id.to_string(),
                    values: presets.get(id).unwrap(),
                },
            })
            .collect()
    }

    fn sample(navigation_id: u64, top: f64, height: f64) -> ScrollSample {
        ScrollSample {
            navigation_id,
            top,
            scroll_height: height,
            client_height: 800.0,
            anchor: None,
        }
    }

    fn synced(registry: &mut GroupRegistry, spaces: &[&str]) -> String {
        registry
            .create(
                members(spaces),
                None,
                SyncSettings {
                    scroll: true,
                    navigation: true,
                },
            )
            .unwrap()
            .id
            .clone()
    }

    // --- R01 presets ---------------------------------------------------------------------

    #[test]
    fn spec043_r01_default_presets_are_mobile_tablet_desktop() {
        let presets = PresetSet::default();
        assert_eq!(
            presets.get("mobile"),
            Some(ViewportPreset {
                width: 390,
                height: 844,
                dpr: 3.0,
                touch: true
            })
        );
        assert_eq!(
            presets.get("tablet"),
            Some(ViewportPreset {
                width: 820,
                height: 1180,
                dpr: 2.0,
                touch: true
            })
        );
        assert_eq!(
            presets.get("desktop"),
            Some(ViewportPreset {
                width: 1440,
                height: 900,
                dpr: 1.0,
                touch: false
            })
        );
        assert_eq!(presets.get("watch"), None);
        for id in PRESET_IDS {
            presets.get(id).unwrap().validate().unwrap();
        }
    }

    #[test]
    fn spec043_r01_presets_are_editable_and_reset() {
        let mut presets = PresetSet::default();
        let phone = ViewportPreset {
            width: 360,
            height: 780,
            dpr: 2.75,
            touch: true,
        };
        presets.set("mobile", phone).unwrap();
        assert_eq!(presets.get("mobile"), Some(phone));
        assert_eq!(presets.saved().len(), 1);
        // Setting the default value back drops the override.
        presets
            .set("mobile", default_preset("mobile").unwrap())
            .unwrap();
        assert!(presets.saved().is_empty());
        presets.set("tablet", phone).unwrap();
        presets.set("desktop", phone).unwrap();
        presets.reset(&["tablet".into()]).unwrap();
        assert_eq!(presets.get("tablet"), default_preset("tablet"));
        assert_eq!(presets.get("desktop"), Some(phone));
        presets.reset(&[]).unwrap();
        assert!(presets.saved().is_empty());
        // Unknown ids and invalid values are refused.
        assert_eq!(
            presets.set("watch", phone).unwrap_err().code,
            "INVALID_ARGUMENT"
        );
        assert!(presets.reset(&["watch".into()]).is_err());
    }

    #[test]
    fn spec043_r01_preset_extremes() {
        let ok = |width, height, dpr| {
            ViewportPreset {
                width,
                height,
                dpr,
                touch: false,
            }
            .validate()
            .is_ok()
        };
        assert!(ok(240, 200, 0.5));
        assert!(ok(3840, 2160, 4.0));
        assert!(!ok(239, 200, 1.0));
        assert!(!ok(240, 199, 1.0));
        assert!(!ok(3841, 900, 1.0));
        assert!(!ok(1440, 2161, 1.0));
        assert!(!ok(390, 844, 0.49));
        assert!(!ok(390, 844, 4.01));
        assert!(!ok(390, 844, f64::NAN));
        assert!(!ok(390, 844, f64::INFINITY));
        let mut presets = PresetSet::default();
        let error = presets
            .set(
                "mobile",
                ViewportPreset {
                    width: 100,
                    height: 844,
                    dpr: 3.0,
                    touch: true,
                },
            )
            .unwrap_err();
        assert!(error.message.contains("240"), "{error:?}");
        // A saved file with an invalid value falls back to the default.
        let mut saved = BTreeMap::new();
        saved.insert(
            "tablet".to_string(),
            ViewportPreset {
                width: 1,
                height: 1,
                dpr: 9.0,
                touch: true,
            },
        );
        saved.insert("watch".to_string(), default_preset("mobile").unwrap());
        let loaded = PresetSet::from_saved(saved);
        assert_eq!(loaded.get("tablet"), default_preset("tablet"));
        assert!(loaded.saved().is_empty());
    }

    // --- R01 composition and capacity --------------------------------------------------------

    #[test]
    fn spec043_r01_members_resolve_named_and_inline_presets() {
        let presets = PresetSet::default();
        let resolved = resolve_members(&named(&["mobile", "tablet", "desktop"]), &presets).unwrap();
        assert_eq!(resolved.len(), 3);
        assert_eq!(resolved[0].preset.as_deref(), Some("mobile"));
        assert_eq!(resolved[0].label, "mobile");
        assert_eq!(resolved[2].values.width, 1440);
        let inline: Vec<PresetRef> = serde_json::from_value(json!([
            "mobile",
            {"label": "Small laptop", "width": 1280, "height": 720}
        ]))
        .unwrap();
        let resolved = resolve_members(&inline, &presets).unwrap();
        assert_eq!(resolved[1].preset, None);
        assert_eq!(resolved[1].label, "Small laptop");
        assert_eq!(resolved[1].values.dpr, 1.0);
        assert!(!resolved[1].values.touch);
        // An inline value without a label is named by its size.
        let inline: Vec<PresetRef> =
            serde_json::from_value(json!(["mobile", {"width": 1280, "height": 720}])).unwrap();
        assert_eq!(
            resolve_members(&inline, &presets).unwrap()[1].label,
            "1280×720"
        );
    }

    #[test]
    fn spec043_r01_members_count_duplicates_and_unknown_ids() {
        let presets = PresetSet::default();
        let error = resolve_members(&named(&["mobile"]), &presets).unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT");
        assert!(error.message.contains("2"), "{error:?}");
        assert!(resolve_members(&named(&[]), &presets).is_err());
        let five: Vec<PresetRef> = serde_json::from_value(json!([
            "mobile", "tablet", "desktop",
            {"width": 1280, "height": 720},
            {"width": 1024, "height": 768}
        ]))
        .unwrap();
        let error = resolve_members(&five, &presets).unwrap_err();
        assert!(error.message.contains("4"), "{error:?}");
        let error = resolve_members(&named(&["mobile", "mobile"]), &presets).unwrap_err();
        assert!(error.message.contains("mobile"), "{error:?}");
        // The same viewport through an inline value is still a duplicate.
        let twin: Vec<PresetRef> = serde_json::from_value(json!([
            "desktop",
            {"width": 1440, "height": 900, "dpr": 1.0, "touch": false}
        ]))
        .unwrap();
        assert!(resolve_members(&twin, &presets).is_err());
        let error = resolve_members(&named(&["mobile", "watch"]), &presets).unwrap_err();
        assert!(error.message.contains("watch"), "{error:?}");
        let bad: Vec<PresetRef> =
            serde_json::from_value(json!(["mobile", {"width": 10, "height": 720}])).unwrap();
        assert!(resolve_members(&bad, &presets).is_err());
        let long = "x".repeat(MAX_PRESET_LABEL_CHARS + 1);
        let bad: Vec<PresetRef> = serde_json::from_value(
            json!(["mobile", {"label": long, "width": 1280, "height": 720}]),
        )
        .unwrap();
        assert!(resolve_members(&bad, &presets).is_err());
    }

    #[test]
    fn spec043_r01_capacity_is_checked_before_creating_and_says_how_many_fit() {
        assert!(check_group_capacity(0, 4, 8).is_ok());
        assert!(check_group_capacity(5, 3, 8).is_ok());
        let error = check_group_capacity(6, 3, 8).unwrap_err();
        assert_eq!(error.code, "SPACE_LIMIT");
        assert!(error.message.contains("2"), "{error:?}");
        let details = error.details.unwrap();
        assert_eq!(details["needed"], 3);
        assert_eq!(details["free"], 2);
        assert_eq!(details["fits"], 2);
        assert_eq!(details["open"], 6);
        assert_eq!(details["max"], 8);
        // Only one free slot: no group fits; the message says how many to close.
        let error = check_group_capacity(7, 3, 8).unwrap_err();
        let details = error.details.clone().unwrap();
        assert_eq!(details["fits"], 0);
        assert_eq!(details["closeToFit"], 2);
        assert!(error.message.contains("close"), "{error:?}");
        let error = check_group_capacity(8, 2, 8).unwrap_err();
        assert_eq!(error.details.unwrap()["closeToFit"], 2);
        // More open than the maximum (closing spaces) never underflows.
        assert!(check_group_capacity(9, 2, 8).is_err());
    }

    // --- R01/R02 query parsing -------------------------------------------------------------

    #[test]
    fn spec043_group_query_parses_every_action() {
        assert_eq!(
            query(json!({"action": "create", "presets": ["mobile", "desktop"], "url": "http://127.0.0.1:8/a", "scroll": true}))
                .parse()
                .unwrap(),
            GroupRequest::Create {
                presets: named(&["mobile", "desktop"]),
                url: Some("http://127.0.0.1:8/a".into()),
                name: None,
                sync: SyncSettings {
                    scroll: true,
                    navigation: false
                },
            }
        );
        assert_eq!(
            query(json!({"action": "list"})).parse().unwrap(),
            GroupRequest::List
        );
        assert_eq!(
            query(json!({"action": "status", "group": "g1"}))
                .parse()
                .unwrap(),
            GroupRequest::Status { group: "g1".into() }
        );
        assert_eq!(
            query(json!({"action": "sync", "group": "g1", "navigation": false}))
                .parse()
                .unwrap(),
            GroupRequest::Sync {
                group: "g1".into(),
                scroll: None,
                navigation: Some(false)
            }
        );
        assert_eq!(
            query(json!({"action": "navigate", "group": "g1", "url": "https://a.test/", "leases": {"s2": "t"}}))
                .parse()
                .unwrap(),
            GroupRequest::Navigate {
                group: "g1".into(),
                url: "https://a.test/".into(),
                leases: BTreeMap::from([("s2".to_string(), "t".to_string())]),
            }
        );
        assert_eq!(
            query(json!({"action": "dissolve", "group": "g1", "close": true}))
                .parse()
                .unwrap(),
            GroupRequest::Dissolve {
                group: "g1".into(),
                close: true
            }
        );
        assert_eq!(
            query(json!({"action": "setPreset", "id": "mobile", "preset": {"width": 360, "height": 780, "dpr": 3.0, "touch": true}}))
                .parse()
                .unwrap(),
            GroupRequest::SetPreset {
                id: "mobile".into(),
                preset: ViewportPreset {
                    width: 360,
                    height: 780,
                    dpr: 3.0,
                    touch: true
                }
            }
        );
        assert_eq!(
            query(json!({"action": "resetPresets"})).parse().unwrap(),
            GroupRequest::ResetPresets { ids: vec![] }
        );
        assert_eq!(
            query(json!({"action": "presets"})).parse().unwrap(),
            GroupRequest::Presets
        );
    }

    #[test]
    fn spec043_group_query_refuses_bad_shapes() {
        let bad = |value: Value| query(value).parse().unwrap_err().code;
        assert_eq!(bad(json!({"action": "explode"})), "INVALID_ARGUMENT");
        assert_eq!(bad(json!({"action": "create"})), "INVALID_ARGUMENT");
        assert_eq!(
            bad(
                json!({"action": "create", "presets": ["mobile", "tablet"], "url": "file:///etc/passwd"})
            ),
            "INVALID_ARGUMENT"
        );
        assert_eq!(bad(json!({"action": "status"})), "INVALID_ARGUMENT");
        assert_eq!(
            bad(json!({"action": "navigate", "group": "g1"})),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            bad(json!({"action": "navigate", "group": "g1", "url": "javascript:alert(1)"})),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            bad(json!({"action": "sync", "group": "g1"})),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            bad(json!({"action": "update", "group": "g1"})),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            bad(json!({"action": "setPreset", "id": "mobile"})),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            bad(
                json!({"action": "setPreset", "id": "watch", "preset": {"width": 360, "height": 780, "dpr": 3.0, "touch": true}})
            ),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            bad(json!({"action": "resetPresets", "ids": ["watch"]})),
            "INVALID_ARGUMENT"
        );
        // Fields that do not belong to the action are refused, not ignored.
        assert_eq!(
            bad(json!({"action": "list", "group": "g1"})),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            bad(json!({"action": "status", "group": "g1", "url": "https://a.test/"})),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            bad(json!({"action": "create", "presets": ["mobile", "tablet"], "close": true})),
            "INVALID_ARGUMENT"
        );
        let long = "n".repeat(MAX_GROUP_NAME_CHARS + 1);
        assert_eq!(
            bad(json!({"action": "create", "presets": ["mobile", "tablet"], "name": long})),
            "INVALID_ARGUMENT"
        );
        // Composition errors surface at validation time, before any space exists.
        assert_eq!(
            bad(json!({"action": "create", "presets": ["mobile"]})),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            bad(json!({"action": "create", "presets": ["mobile", "mobile"]})),
            "INVALID_ARGUMENT"
        );
    }

    // --- R01 registry -------------------------------------------------------------------------

    #[test]
    fn spec043_r01_registry_creates_groups_with_a_leader_and_refuses_shared_spaces() {
        let mut registry = GroupRegistry::default();
        let group = registry
            .create(
                members(&["a", "b", "c"]),
                Some("Home".into()),
                SyncSettings::default(),
            )
            .unwrap()
            .clone();
        assert_eq!(group.id, "g1");
        assert_eq!(group.leader, "a");
        assert_eq!(group.name, "Home");
        assert_eq!(group.sync.mode(), "independent");
        let view = group.view();
        assert_eq!(view["members"][0]["leader"], true);
        assert_eq!(view["members"][1]["leader"], false);
        assert_eq!(view["members"][0]["width"], 390);
        assert_eq!(view["members"][0]["preset"], "mobile");
        // A space belongs to one group at most.
        let error = registry
            .create(members(&["c", "d"]), None, SyncSettings::default())
            .unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT");
        assert!(error.message.contains('c'), "{error:?}");
        // Unnamed groups get a readable default and a new id.
        let second = registry
            .create(members(&["d", "e"]), None, SyncSettings::default())
            .unwrap();
        assert_eq!(second.id, "g2");
        assert!(!second.name.is_empty());
        assert_eq!(registry.group_of("e").unwrap().id, "g2");
        assert!(
            registry
                .create(members(&["x"]), None, SyncSettings::default())
                .is_err()
        );
    }

    #[test]
    fn spec043_r01_leader_name_and_sync_changes_bump_the_generation() {
        let mut registry = GroupRegistry::default();
        let id = synced(&mut registry, &["a", "b", "c"]);
        let start = registry.get(&id).unwrap().generation;
        registry.set_leader(&id, "b").unwrap();
        assert_eq!(registry.get(&id).unwrap().leader, "b");
        assert!(registry.get(&id).unwrap().generation > start);
        assert!(registry.set_leader(&id, "zzz").is_err());
        assert!(registry.set_leader("g9", "a").is_err());
        let before = registry.get(&id).unwrap().generation;
        registry.set_sync(&id, Some(false), None).unwrap();
        let group = registry.get(&id).unwrap();
        assert!(!group.sync.scroll && group.sync.navigation);
        assert!(group.generation > before);
        registry.set_sync(&id, None, Some(false)).unwrap();
        assert_eq!(registry.get(&id).unwrap().sync.mode(), "independent");
        registry.set_name(&id, "Checkout").unwrap();
        assert_eq!(registry.get(&id).unwrap().name, "Checkout");
        assert!(registry.set_name(&id, "").is_err());
        let dissolved = registry.dissolve(&id).unwrap();
        assert_eq!(dissolved.spaces(), vec!["a", "b", "c"]);
        assert!(registry.get(&id).is_none());
        assert!(registry.dissolve(&id).is_err());
    }

    #[test]
    fn spec043_r02_deleting_the_leader_promotes_the_next_member_or_dissolves() {
        let mut registry = GroupRegistry::default();
        let id = synced(&mut registry, &["a", "b", "c"]);
        let before = registry.get(&id).unwrap().generation;
        let change = registry.remove_space("a").unwrap();
        assert_eq!(
            change,
            MembershipChange {
                group: id.clone(),
                promoted: Some("b".into()),
                dissolved: false
            }
        );
        let group = registry.get(&id).unwrap();
        assert_eq!(group.leader, "b");
        assert_eq!(group.spaces(), vec!["b", "c"]);
        assert!(group.generation > before);
        // A follower leaving keeps the leader.
        registry.set_leader(&id, "c").unwrap();
        let change = registry.remove_space("b").unwrap();
        assert_eq!(change.promoted, None);
        assert!(change.dissolved, "one member left: the group dissolves");
        assert!(registry.get(&id).is_none());
        assert!(registry.group_of("c").is_none());
        // Spaces outside every group are ignored.
        assert_eq!(registry.remove_space("zzz"), None);
        // Promotion follows the member order after the leader.
        let id = synced(&mut registry, &["p", "q", "r", "s"]);
        registry.set_leader(&id, "r").unwrap();
        assert_eq!(
            registry.remove_space("r").unwrap().promoted.as_deref(),
            Some("s")
        );
        registry.set_leader(&id, "s").unwrap();
        assert_eq!(
            registry.remove_space("s").unwrap().promoted.as_deref(),
            Some("p")
        );
    }

    // --- R02 scroll math ------------------------------------------------------------------------

    #[test]
    fn spec043_r02_spa_main_container_is_the_scroller_when_the_document_does_not_scroll() {
        let candidate = |scroll_height: f64, client_height: f64, visible: f64| ScrollCandidate {
            scroll_height,
            client_height,
            visible,
        };
        // The document scrolls: it is the scroller, whatever the containers.
        assert_eq!(
            pick_scroll_container(3000.0, 800.0, &[candidate(5000.0, 700.0, 0.9)]),
            None
        );
        // SPA shell: body fixed, `main` scrolls and fills most of the viewport.
        let shell = [
            candidate(400.0, 200.0, 0.1),  // a small inner list under the center
            candidate(6000.0, 740.0, 0.9), // main
        ];
        assert_eq!(pick_scroll_container(800.0, 800.0, &shell), Some(1));
        // Within the 1 px tolerance the document does not scroll.
        assert_eq!(pick_scroll_container(800.9, 800.0, &shell), Some(1));
        // Only small or non-scrolling containers: nothing to sync (the document).
        let small = [candidate(900.0, 300.0, 0.3), candidate(740.0, 740.0, 0.95)];
        assert_eq!(pick_scroll_container(800.0, 800.0, &small), None);
        // Equal share: the outermost (later) one wins; NaN never wins.
        let nested = [candidate(4000.0, 700.0, 0.8), candidate(4100.0, 700.0, 0.8)];
        assert_eq!(pick_scroll_container(800.0, 800.0, &nested), Some(1));
        let broken = [candidate(4000.0, 700.0, f64::NAN)];
        assert_eq!(pick_scroll_container(800.0, 800.0, &broken), None);
        // Exactly at the threshold counts.
        let half = [candidate(4000.0, 700.0, DOMINANT_SCROLLER_FRACTION)];
        assert_eq!(pick_scroll_container(800.0, 800.0, &half), Some(0));
    }

    #[test]
    fn spec043_r02_scroll_fraction_is_clamped() {
        assert_eq!(scroll_fraction(0.0, 2000.0, 800.0), 0.0);
        assert_eq!(scroll_fraction(600.0, 2000.0, 800.0), 0.5);
        assert_eq!(scroll_fraction(1200.0, 2000.0, 800.0), 1.0);
        // Overscroll (elastic) and negative tops are clamped.
        assert_eq!(scroll_fraction(1500.0, 2000.0, 800.0), 1.0);
        assert_eq!(scroll_fraction(-30.0, 2000.0, 800.0), 0.0);
        // A page that does not scroll divides by 1, never by zero.
        assert_eq!(scroll_fraction(0.0, 800.0, 800.0), 0.0);
        assert_eq!(scroll_fraction(0.5, 800.0, 800.0), 0.5);
        assert_eq!(scroll_fraction(10.0, 500.0, 800.0), 1.0);
        assert_eq!(scroll_fraction(f64::NAN, 2000.0, 800.0), 0.0);
    }

    #[test]
    fn spec043_r02_target_top_prefers_the_anchor_and_falls_back_to_the_fraction() {
        let anchor = ScrollAnchor {
            selector: "#pricing".into(),
            offset: 100.0,
        };
        // Anchor present in the target at document top 1500: keep it 100 px below the top.
        assert_eq!(
            scroll_target_top(Some(1500.0), Some(&anchor), 0.2, 5000.0, 900.0),
            (1400.0, ScrollMethod::Anchor)
        );
        // The anchor result is clamped to the target's range.
        assert_eq!(
            scroll_target_top(Some(50.0), Some(&anchor), 0.2, 5000.0, 900.0),
            (0.0, ScrollMethod::Anchor)
        );
        assert_eq!(
            scroll_target_top(Some(4900.0), Some(&anchor), 0.2, 5000.0, 900.0),
            (4100.0, ScrollMethod::Anchor)
        );
        // Missing in the target (or no anchor at all): fraction of the target's own range.
        assert_eq!(
            scroll_target_top(None, Some(&anchor), 0.5, 5000.0, 1000.0),
            (2000.0, ScrollMethod::Fraction)
        );
        assert_eq!(
            scroll_target_top(None, None, 0.25, 3000.0, 1000.0),
            (500.0, ScrollMethod::Fraction)
        );
        // Different heights: the same fraction lands proportionally.
        assert_eq!(scroll_target_top(None, None, 1.0, 1800.0, 844.0).0, 956.0);
        assert_eq!(scroll_target_top(None, None, 7.0, 1800.0, 844.0).0, 956.0);
        assert_eq!(scroll_target_top(None, None, -1.0, 1800.0, 844.0).0, 0.0);
        // A target that cannot scroll stays at 0.
        assert_eq!(scroll_target_top(None, None, 0.7, 600.0, 844.0).0, 0.0);
        assert_eq!(
            scroll_target_top(Some(f64::NAN), Some(&anchor), 0.5, 2000.0, 1000.0),
            (500.0, ScrollMethod::Fraction)
        );
    }

    // --- R02 scroll synchronizer -------------------------------------------------------------

    #[test]
    fn spec043_r02_a_moved_member_drives_the_others() {
        let mut registry = GroupRegistry::default();
        let id = synced(&mut registry, &["a", "b", "c"]);
        let group = registry.get_mut(&id).unwrap();
        // First poll only records baselines.
        let first = group.observe_scroll(&[
            ("a".into(), sample(1, 0.0, 3000.0)),
            ("b".into(), sample(1, 0.0, 4000.0)),
            ("c".into(), sample(1, 0.0, 2000.0)),
        ]);
        assert!(first.applies.is_empty());
        let mut moved = sample(1, 1100.0, 3000.0);
        moved.anchor = Some(ScrollAnchor {
            selector: "#faq".into(),
            offset: 40.0,
        });
        let decision = group.observe_scroll(&[
            ("a".into(), moved),
            ("b".into(), sample(1, 0.0, 4000.0)),
            ("c".into(), sample(1, 0.0, 2000.0)),
        ]);
        assert_eq!(decision.source.as_deref(), Some("a"));
        let targets: Vec<&str> = decision.applies.iter().map(|a| a.target.as_str()).collect();
        assert_eq!(targets, vec!["b", "c"]);
        let apply = &decision.applies[0];
        assert_eq!(apply.fraction, 0.5);
        assert_eq!(apply.anchor.as_ref().unwrap().selector, "#faq");
        assert_eq!(apply.navigation_id, 1);
        assert_eq!(apply.group_generation, group.generation);
        // Sync off: nothing is observed.
        group.sync.scroll = false;
        let off = group.observe_scroll(&[("a".into(), sample(1, 2000.0, 3000.0))]);
        assert!(off.applies.is_empty());
    }

    #[test]
    fn spec043_r02_one_source_per_poll_and_the_leader_wins_a_tie() {
        let mut registry = GroupRegistry::default();
        let id = synced(&mut registry, &["a", "b", "c"]);
        registry.set_leader(&id, "c").unwrap();
        let group = registry.get_mut(&id).unwrap();
        let rest = [
            ("a".to_string(), sample(1, 0.0, 3000.0)),
            ("b".to_string(), sample(1, 0.0, 3000.0)),
            ("c".to_string(), sample(1, 0.0, 3000.0)),
        ];
        group.observe_scroll(&rest);
        let decision = group.observe_scroll(&[
            ("a".into(), sample(1, 300.0, 3000.0)),
            ("b".into(), sample(1, 600.0, 3000.0)),
            ("c".into(), sample(1, 900.0, 3000.0)),
        ]);
        assert_eq!(decision.source.as_deref(), Some("c"));
        assert_eq!(decision.applies.len(), 2);
        // Without the leader moving, the first member in order drives.
        let mut registry = GroupRegistry::default();
        let id = synced(&mut registry, &["a", "b", "c"]);
        let group = registry.get_mut(&id).unwrap();
        group.observe_scroll(&rest);
        let decision = group.observe_scroll(&[
            ("a".into(), sample(1, 0.0, 3000.0)),
            ("b".into(), sample(1, 600.0, 3000.0)),
            ("c".into(), sample(1, 900.0, 3000.0)),
        ]);
        assert_eq!(decision.source.as_deref(), Some("b"));
        // A sub-pixel change is not a scroll.
        let decision = group.observe_scroll(&[
            ("a".into(), sample(1, 0.5, 3000.0)),
            ("b".into(), sample(1, 600.0, 3000.0)),
            ("c".into(), sample(1, 900.0, 3000.0)),
        ]);
        assert!(decision.source.is_none());
    }

    #[test]
    fn spec043_r02_an_applied_scroll_does_not_bounce_back_to_the_source() {
        let mut registry = GroupRegistry::default();
        let id = synced(&mut registry, &["a", "b"]);
        let group = registry.get_mut(&id).unwrap();
        group.observe_scroll(&[
            ("a".into(), sample(1, 0.0, 3000.0)),
            ("b".into(), sample(1, 0.0, 2000.0)),
        ]);
        let decision = group.observe_scroll(&[
            ("a".into(), sample(1, 1100.0, 3000.0)),
            ("b".into(), sample(1, 0.0, 2000.0)),
        ]);
        let apply = decision.applies[0].clone();
        // The target landed at 600 (fraction 0.5 of 1200).
        group.record_applied(&apply, 600.0, ScrollMethod::Fraction);
        assert_eq!(group.scroll_stats.applied, 1);
        assert_eq!(group.scroll_stats.fraction, 1);
        assert_eq!(group.scroll_stats.last_source.as_deref(), Some("a"));
        // Next poll: the target reads its applied position. Nothing goes back to `a`.
        let next = group.observe_scroll(&[
            ("a".into(), sample(1, 1100.0, 3000.0)),
            ("b".into(), sample(1, 600.0, 2000.0)),
        ]);
        assert!(next.applies.is_empty(), "{next:?}");
        assert!(next.source.is_none());
        // Even when the page settles a pixel off (scroll anchoring), it is our echo.
        let mut registry = GroupRegistry::default();
        let id = synced(&mut registry, &["a", "b"]);
        let group = registry.get_mut(&id).unwrap();
        group.observe_scroll(&[
            ("a".into(), sample(1, 0.0, 3000.0)),
            ("b".into(), sample(1, 0.0, 2000.0)),
        ]);
        let apply = group
            .observe_scroll(&[
                ("a".into(), sample(1, 1100.0, 3000.0)),
                ("b".into(), sample(1, 0.0, 2000.0)),
            ])
            .applies[0]
            .clone();
        group.record_applied(&apply, 600.0, ScrollMethod::Anchor);
        let next = group.observe_scroll(&[
            ("a".into(), sample(1, 1100.0, 3000.0)),
            ("b".into(), sample(1, 601.5, 2000.0)),
        ]);
        assert!(next.applies.is_empty(), "{next:?}");
        assert_eq!(group.scroll_stats.echoes_suppressed, 1);
        assert_eq!(group.scroll_stats.anchor, 1);
        // A real user scroll on the target afterwards drives the others again.
        let back = group.observe_scroll(&[
            ("a".into(), sample(1, 1100.0, 3000.0)),
            ("b".into(), sample(1, 100.0, 2000.0)),
        ]);
        assert_eq!(back.source.as_deref(), Some("b"));
        assert_eq!(back.applies[0].target, "a");
    }

    #[test]
    fn spec043_r02_a_navigation_mid_scroll_discards_the_event() {
        let mut registry = GroupRegistry::default();
        let id = synced(&mut registry, &["a", "b"]);
        let group = registry.get_mut(&id).unwrap();
        group.observe_scroll(&[
            ("a".into(), sample(1, 900.0, 3000.0)),
            ("b".into(), sample(1, 900.0, 3000.0)),
        ]);
        // `a` navigated: its scroll went back to 0 with a new navigation. Not a user scroll.
        let decision = group.observe_scroll(&[
            ("a".into(), sample(2, 0.0, 3000.0)),
            ("b".into(), sample(1, 900.0, 3000.0)),
        ]);
        assert!(decision.applies.is_empty(), "{decision:?}");
        assert_eq!(
            decision.discarded,
            vec![("a".to_string(), ScrollDiscard::NavigationChanged)]
        );
        assert_eq!(group.scroll_stats.discarded_navigation, 1);
        // The new navigation is the new baseline: a later scroll on it propagates.
        let decision = group.observe_scroll(&[
            ("a".into(), sample(2, 300.0, 3000.0)),
            ("b".into(), sample(1, 900.0, 3000.0)),
        ]);
        assert_eq!(decision.source.as_deref(), Some("a"));
        // The apply carries the target's navigation; a target that navigated since is dropped.
        let apply = decision.applies[0].clone();
        assert_eq!(apply.check(1, group.generation), Ok(()));
        assert_eq!(
            apply.check(2, group.generation),
            Err(ScrollDiscard::NavigationChanged)
        );
        assert_eq!(
            apply.check(1, group.generation + 1),
            Err(ScrollDiscard::GroupChanged)
        );
        // Recording an apply decided on an older generation does nothing.
        let mut stale = apply.clone();
        stale.group_generation = group.generation + 7;
        group.record_applied(&stale, 300.0, ScrollMethod::Fraction);
        assert_eq!(group.scroll_stats.applied, 0);
    }

    #[test]
    fn spec043_r02_changing_the_group_resets_the_scroll_baselines() {
        let mut registry = GroupRegistry::default();
        let id = synced(&mut registry, &["a", "b", "c"]);
        {
            let group = registry.get_mut(&id).unwrap();
            group.observe_scroll(&[
                ("a".into(), sample(1, 0.0, 3000.0)),
                ("b".into(), sample(1, 0.0, 3000.0)),
                ("c".into(), sample(1, 0.0, 3000.0)),
            ]);
        }
        // Turning scroll sync off and on again: positions taken while off do not replay.
        registry.set_sync(&id, Some(false), None).unwrap();
        registry.set_sync(&id, Some(true), None).unwrap();
        let group = registry.get_mut(&id).unwrap();
        let decision = group.observe_scroll(&[
            ("a".into(), sample(1, 500.0, 3000.0)),
            ("b".into(), sample(1, 0.0, 3000.0)),
            ("c".into(), sample(1, 0.0, 3000.0)),
        ]);
        assert!(decision.applies.is_empty(), "{decision:?}");
    }

    // --- R02 navigation synchronizer -----------------------------------------------------------

    #[test]
    fn spec043_r02_a_committed_url_is_repeated_once_without_ping_pong() {
        let mut registry = GroupRegistry::default();
        let id = synced(&mut registry, &["a", "b", "c"]);
        let group = registry.get_mut(&id).unwrap();
        let home = "http://127.0.0.1:9/home".to_string();
        let next = "http://127.0.0.1:9/next".to_string();
        assert!(
            group
                .observe_navigation(
                    &[
                        ("a".into(), 1, home.clone()),
                        ("b".into(), 1, home.clone()),
                        ("c".into(), 1, home.clone())
                    ],
                    1_000
                )
                .is_none()
        );
        // `b` followed a link.
        let propagation = group
            .observe_navigation(
                &[
                    ("a".into(), 1, home.clone()),
                    ("b".into(), 2, next.clone()),
                    ("c".into(), 1, home.clone()),
                ],
                1_100,
            )
            .unwrap();
        assert_eq!(propagation.source, "b");
        assert_eq!(propagation.url, next);
        assert_eq!(propagation.targets, vec!["a", "c"]);
        for target in &propagation.targets {
            group.note_navigated(target, 1_100);
        }
        // The targets commit (and one redirects to a mobile host): quiet, no bounce.
        let mobile = "http://m.127.0.0.1.test:9/next".to_string();
        assert!(
            group
                .observe_navigation(
                    &[
                        ("a".into(), 3, next.clone()),
                        ("b".into(), 2, next.clone()),
                        ("c".into(), 4, mobile.clone()),
                    ],
                    1_400
                )
                .is_none()
        );
        assert_eq!(group.navigation_stats.suppressed, 2);
        // After the quiet window a real navigation in `c` drives again.
        let later = "http://127.0.0.1:9/later".to_string();
        let propagation = group
            .observe_navigation(
                &[
                    ("a".into(), 3, next.clone()),
                    ("b".into(), 2, next.clone()),
                    ("c".into(), 5, later.clone()),
                ],
                1_100 + NAVIGATION_QUIET_MS + 1,
            )
            .unwrap();
        assert_eq!(propagation.source, "c");
        // Members already on that URL are skipped.
        let mut registry = GroupRegistry::default();
        let id = synced(&mut registry, &["a", "b"]);
        let group = registry.get_mut(&id).unwrap();
        group.observe_navigation(
            &[("a".into(), 1, home.clone()), ("b".into(), 1, next.clone())],
            0,
        );
        assert!(
            group
                .observe_navigation(
                    &[("a".into(), 2, next.clone()), ("b".into(), 1, next.clone())],
                    10
                )
                .is_none()
        );
    }

    #[test]
    fn spec043_r02_only_allowed_urls_propagate_and_sync_off_is_independent() {
        let mut registry = GroupRegistry::default();
        let id = synced(&mut registry, &["a", "b"]);
        let group = registry.get_mut(&id).unwrap();
        let home = "http://127.0.0.1:9/home".to_string();
        group.observe_navigation(
            &[("a".into(), 1, home.clone()), ("b".into(), 1, home.clone())],
            0,
        );
        for url in [
            "about:blank",
            "data:text/html,x",
            "chrome-error://chromewebdata/",
            "file:///etc/hosts",
        ] {
            assert!(
                group
                    .observe_navigation(
                        &[
                            ("a".into(), 2, url.to_string()),
                            ("b".into(), 1, home.clone())
                        ],
                        10
                    )
                    .is_none(),
                "{url} must not propagate"
            );
        }
        group.sync.navigation = false;
        assert!(
            group
                .observe_navigation(
                    &[
                        ("a".into(), 3, "http://127.0.0.1:9/x".into()),
                        ("b".into(), 1, home.clone())
                    ],
                    20
                )
                .is_none()
        );
    }

    #[test]
    fn spec043_group_capability_lists_the_contract() {
        let caps = group_capability();
        assert_eq!(caps["minMembers"], 2);
        assert_eq!(caps["maxMembers"], 4);
        assert_eq!(caps["presets"], json!(["mobile", "tablet", "desktop"]));
        assert_eq!(
            caps["mcp"],
            json!({"workspace": ["create", "list", "status", "dissolve", "presets"],
                   "act": ["navigate", "sync", "update"]})
        );
        // Every MCP action is a group action, none twice, and the preset edits stay out.
        for action in GROUP_MCP_WORKSPACE.iter().chain(GROUP_MCP_ACT.iter()) {
            assert!(GROUP_ACTIONS.contains(action), "{action}");
            assert!(!(GROUP_MCP_WORKSPACE.contains(action) && GROUP_MCP_ACT.contains(action)));
        }
        for user_only in ["setPreset", "resetPresets"] {
            assert!(
                !GROUP_MCP_WORKSPACE.contains(&user_only) && !GROUP_MCP_ACT.contains(&user_only)
            );
        }
    }
}
