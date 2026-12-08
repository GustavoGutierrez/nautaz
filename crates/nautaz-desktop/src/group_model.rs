//! Spec 043-A: pure model of the review groups in the window. The host owns the groups
//! (`group` command); the window reads their views, orders the mosaic so the members of a
//! group sit together, labels each panel and edits the saved viewport presets. Drawing is
//! in `group_ui.rs`.

use crate::i18n::{Key, Locale, tr, tr_n};
use nautaz_protocol::{GroupQuery, MAX_SPACES, PRESET_IDS, ViewportPreset};
use serde_json::{Value, json};

/// Presets of the one-click «Grupo responsive» button, in mosaic order.
pub const ONE_CLICK_PRESETS: [&str; 3] = ["mobile", "tablet", "desktop"];

/// One member as the window shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct MemberInfo {
    pub space: String,
    /// Preset id (`mobile`…) or `None` for an inline viewport.
    pub preset: Option<String>,
    pub label: String,
    pub width: u32,
    pub height: u32,
    pub leader: bool,
}

/// One group as the window shows it (from `ReviewGroup::view`).
#[derive(Debug, Clone, PartialEq)]
pub struct GroupInfo {
    pub id: String,
    pub name: String,
    pub leader: String,
    pub members: Vec<MemberInfo>,
    pub scroll: bool,
    pub navigation: bool,
}

impl GroupInfo {
    pub fn from_view(view: &Value) -> Option<GroupInfo> {
        let members = view
            .get("members")?
            .as_array()?
            .iter()
            .filter_map(|member| {
                Some(MemberInfo {
                    space: member.get("space")?.as_str()?.to_owned(),
                    preset: member
                        .get("preset")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    label: member
                        .get("label")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    width: member.get("width").and_then(Value::as_u64).unwrap_or(0) as u32,
                    height: member.get("height").and_then(Value::as_u64).unwrap_or(0) as u32,
                    leader: member
                        .get("leader")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                })
            })
            .collect();
        Some(GroupInfo {
            id: view.get("id")?.as_str()?.to_owned(),
            name: view.get("name")?.as_str()?.to_owned(),
            leader: view.get("leader")?.as_str()?.to_owned(),
            members,
            scroll: view["sync"]["scroll"].as_bool().unwrap_or(false),
            navigation: view["sync"]["navigation"].as_bool().unwrap_or(false),
        })
    }

    /// Both syncs on = «Sincronizado»; anything else is independent control.
    pub fn synced(&self) -> bool {
        self.scroll && self.navigation
    }

    /// Name shown in the group bar: the member labels translated when they are presets.
    pub fn display_name(&self, locale: Locale) -> String {
        let defaults: Vec<String> = self.members.iter().map(|m| m.label.clone()).collect();
        if self.name == defaults.join(" · ") {
            self.members
                .iter()
                .map(|m| member_label(locale, m))
                .collect::<Vec<_>>()
                .join(" · ")
        } else {
            self.name.clone()
        }
    }
}

/// Localized name of a preset id (`None` for an unknown id).
pub fn preset_name(locale: Locale, id: &str) -> Option<&'static str> {
    Some(tr(
        locale,
        match id {
            "mobile" => Key::PresetMobile,
            "tablet" => Key::PresetTablet,
            "desktop" => Key::PresetDesktop,
            _ => return None,
        },
    ))
}

/// What a panel of a member says: preset name (or its own label) and viewport.
pub fn member_label(locale: Locale, member: &MemberInfo) -> String {
    member
        .preset
        .as_deref()
        .filter(|id| member.label == *id)
        .and_then(|id| preset_name(locale, id))
        .map(str::to_owned)
        .unwrap_or_else(|| member.label.clone())
}

/// The groups of the engine views, skipping malformed ones.
pub fn parse_groups(views: &[Value]) -> Vec<GroupInfo> {
    views.iter().filter_map(GroupInfo::from_view).collect()
}

/// Mosaic order: the spaces keep their order, except that the members of a group are
/// pulled together (in member order) at the position of the first one.
pub fn mosaic_order(ids: &[String], groups: &[GroupInfo]) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(ids.len());
    for id in ids {
        if out.contains(id) {
            continue;
        }
        match groups
            .iter()
            .find(|g| g.members.iter().any(|m| m.space == *id))
        {
            Some(group) => {
                for member in &group.members {
                    if ids.contains(&member.space) && !out.contains(&member.space) {
                        out.push(member.space.clone());
                    }
                }
            }
            None => out.push(id.clone()),
        }
    }
    out
}

/// The badge a member's panel carries.
#[derive(Debug, Clone, PartialEq)]
pub struct MemberBadge {
    pub group: String,
    pub label: String,
    pub leader: bool,
    pub tooltip: String,
}

pub fn member_badge(locale: Locale, space: &str, groups: &[GroupInfo]) -> Option<MemberBadge> {
    let group = groups
        .iter()
        .find(|g| g.members.iter().any(|m| m.space == space))?;
    let member = group.members.iter().find(|m| m.space == space)?;
    let leader = group.leader == space;
    let mut tooltip = tr_n(locale, Key::GroupMemberTooltip, group.display_name(locale));
    if leader {
        tooltip.push('\n');
        tooltip.push_str(tr(locale, Key::GroupLeaderTooltip));
    }
    Some(MemberBadge {
        group: group.id.clone(),
        label: member_label(locale, member),
        leader,
        tooltip,
    })
}

/// Whether the one-click group fits now: `Err(n)` = close `n` spaces first.
pub fn one_click_room(open: usize) -> Result<(), usize> {
    let needed = ONE_CLICK_PRESETS.len();
    let free = MAX_SPACES.saturating_sub(open);
    if free >= needed {
        Ok(())
    } else {
        Err(needed - free)
    }
}

fn query(value: Value) -> Box<GroupQuery> {
    Box::new(serde_json::from_value(value).expect("window-built group query"))
}

/// `group create` of the one-click button.
pub fn create_query() -> Box<GroupQuery> {
    query(json!({"action": "create", "presets": ONE_CLICK_PRESETS}))
}

/// `group sync` for one toggle (`None` keeps the other one as it is).
pub fn sync_query(group: &str, scroll: Option<bool>, navigation: Option<bool>) -> Box<GroupQuery> {
    let mut value = json!({"action": "sync", "group": group});
    if let Some(scroll) = scroll {
        value["scroll"] = json!(scroll);
    }
    if let Some(navigation) = navigation {
        value["navigation"] = json!(navigation);
    }
    query(value)
}

/// The mode switch: «Sincronizado» turns both syncs on, «Independiente» both off.
pub fn mode_query(group: &str, synced: bool) -> Box<GroupQuery> {
    sync_query(group, Some(synced), Some(synced))
}

pub fn dissolve_query(group: &str) -> Box<GroupQuery> {
    query(json!({"action": "dissolve", "group": group}))
}

pub fn set_preset_query(id: &str, preset: ViewportPreset) -> Box<GroupQuery> {
    query(json!({"action": "setPreset", "id": id, "preset": preset}))
}

pub fn reset_presets_query() -> Box<GroupQuery> {
    query(json!({"action": "resetPresets"}))
}

/// One preset row of the settings section (from `PresetSet::view`).
#[derive(Debug, Clone, PartialEq)]
pub struct PresetRow {
    pub id: String,
    pub preset: ViewportPreset,
    pub default: ViewportPreset,
    pub saved: bool,
}

pub fn parse_presets(view: &Value) -> Vec<PresetRow> {
    view.as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|row| {
                    Some(PresetRow {
                        id: row.get("id")?.as_str()?.to_owned(),
                        preset: serde_json::from_value(row.get("preset")?.clone()).ok()?,
                        default: serde_json::from_value(row.get("default")?.clone()).ok()?,
                        saved: row.get("saved").and_then(Value::as_bool).unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// What the person types in a preset row.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PresetInput {
    pub width: String,
    pub height: String,
    pub dpr: String,
    pub touch: bool,
}

/// `2.0` → `"2"`, `2.625` → `"2.625"`, `2.5` in Spanish → `"2,5"`.
pub fn dpr_text(locale: Locale, dpr: f64) -> String {
    let text = format!("{dpr}");
    match locale {
        Locale::Es => text.replace('.', ","),
        Locale::En => text,
    }
}

impl PresetInput {
    pub fn from_preset(locale: Locale, preset: ViewportPreset) -> PresetInput {
        PresetInput {
            width: preset.width.to_string(),
            height: preset.height.to_string(),
            dpr: dpr_text(locale, preset.dpr),
            touch: preset.touch,
        }
    }

    /// The preset typed, or `None` when a field is not a number or out of range.
    pub fn parse(&self) -> Option<ViewportPreset> {
        let preset = ViewportPreset {
            width: self.width.trim().parse().ok()?,
            height: self.height.trim().parse().ok()?,
            dpr: self.dpr.trim().replace(',', ".").parse().ok()?,
            touch: self.touch,
        };
        preset.validate().ok()?;
        Some(preset)
    }
}

/// One-line summary of a preset: `390 × 844 · DPR 3 · táctil`.
pub fn preset_summary(locale: Locale, preset: ViewportPreset) -> String {
    let mut text = format!(
        "{} × {} · DPR {}",
        preset.width,
        preset.height,
        dpr_text(locale, preset.dpr)
    );
    if preset.touch {
        text.push_str(" · ");
        text.push_str(&tr(locale, Key::ViewportsTouch).to_lowercase());
    }
    text
}

/// The ids every preset section must show (the protocol's fixed set).
pub fn preset_ids() -> &'static [&'static str] {
    &PRESET_IDS
}

/// Spec 043-A: one scale for every preset preview of «Viewports», so the frames keep
/// their real proportions to each other (a phone is smaller than a desktop), fitted in a
/// `box_w`×`box_h` cell. Never above 1 and never 0.
pub fn preview_scale(sizes: &[(u32, u32)], box_w: f32, box_h: f32) -> f32 {
    let widest = sizes.iter().map(|s| s.0).max().unwrap_or(1).max(1) as f32;
    let tallest = sizes.iter().map(|s| s.1).max().unwrap_or(1).max(1) as f32;
    (box_w / widest)
        .min(box_h / tallest)
        .clamp(f32::EPSILON, 1.0)
}

/// Size of one preview frame at `scale`, at least `min` px a side so it stays visible.
pub fn preview_size(width: u32, height: u32, scale: f32, min: f32) -> (f32, f32) {
    (
        (width as f32 * scale).max(min),
        (height as f32 * scale).max(min),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec043_r01_preset_previews_share_one_scale_and_keep_proportions() {
        let sizes = [(390, 844), (820, 1180), (1440, 900)];
        let scale = preview_scale(&sizes, 144.0, 96.0);
        // The tallest (1180) fills the height; the widest (1440) stays inside the width.
        assert!((scale - 96.0 / 1180.0).abs() < 1e-6);
        let (w, h) = preview_size(390, 844, scale, 12.0);
        assert!((w / h - 390.0 / 844.0).abs() < 0.01);
        let (dw, _) = preview_size(1440, 900, scale, 12.0);
        assert!(dw <= 144.0 && dw > w);
        assert_eq!(preview_size(10, 10, scale, 12.0), (12.0, 12.0));
        assert_eq!(preview_scale(&[], 100.0, 100.0), 1.0);
        assert_eq!(preview_scale(&[(50, 50)], 100.0, 100.0), 1.0);
    }
    use nautaz_protocol::default_preset;

    fn group(id: &str, members: &[&str], leader: &str) -> GroupInfo {
        GroupInfo {
            id: id.into(),
            name: members.join(" · "),
            leader: leader.into(),
            members: members
                .iter()
                .map(|space| MemberInfo {
                    space: (*space).into(),
                    preset: None,
                    label: (*space).into(),
                    width: 100,
                    height: 100,
                    leader: *space == leader,
                })
                .collect(),
            scroll: false,
            navigation: false,
        }
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn spec043_group_members_sit_together_in_the_mosaic() {
        let groups = [group("g1", &["s5", "s2", "s6"], "s5")];
        assert_eq!(
            mosaic_order(&ids(&["s1", "s2", "s3", "s5", "s6"]), &groups),
            ids(&["s1", "s5", "s2", "s6", "s3"])
        );
        // No groups: the order is untouched; a member that vanished is skipped.
        assert_eq!(mosaic_order(&ids(&["s2", "s1"]), &[]), ids(&["s2", "s1"]));
        assert_eq!(
            mosaic_order(&ids(&["s6", "s2"]), &groups),
            ids(&["s2", "s6"])
        );
    }

    #[test]
    fn spec043_group_views_parse_and_label_the_panels() {
        let view = json!({
            "id": "g1", "name": "mobile · desktop", "leader": "s1", "generation": 1,
            "members": [
                {"space": "s1", "preset": "mobile", "label": "mobile", "width": 390, "height": 844, "dpr": 3.0, "touch": true, "leader": true},
                {"space": "s2", "preset": "desktop", "label": "desktop", "width": 1440, "height": 900, "dpr": 1.0, "touch": false, "leader": false}
            ],
            "sync": {"scroll": true, "navigation": false, "mode": "synced"}
        });
        let groups = parse_groups(&[view, json!({"broken": true})]);
        assert_eq!(groups.len(), 1);
        assert!(groups[0].scroll && !groups[0].synced());
        assert_eq!(groups[0].display_name(Locale::Es), "Móvil · Escritorio");
        assert_eq!(groups[0].display_name(Locale::En), "Mobile · Desktop");
        let badge = member_badge(Locale::Es, "s1", &groups).unwrap();
        assert!(badge.leader);
        assert_eq!(badge.label, "Móvil");
        assert!(badge.tooltip.contains("Móvil · Escritorio"));
        assert!(!member_badge(Locale::En, "s2", &groups).unwrap().leader);
        assert_eq!(member_badge(Locale::En, "s9", &groups), None);
    }

    #[test]
    fn spec043_one_click_group_says_how_many_spaces_to_close() {
        assert_eq!(one_click_room(0), Ok(()));
        assert_eq!(one_click_room(5), Ok(()));
        assert_eq!(one_click_room(6), Err(1));
        assert_eq!(one_click_room(8), Err(3));
    }

    #[test]
    fn spec043_queries_are_valid_group_commands() {
        for query in [
            create_query(),
            sync_query("g1", Some(true), None),
            mode_query("g1", false),
            dissolve_query("g1"),
            set_preset_query("mobile", default_preset("tablet").unwrap()),
            reset_presets_query(),
        ] {
            query.parse().unwrap();
        }
        assert_eq!(sync_query("g1", None, Some(true)).scroll, None);
    }

    #[test]
    fn spec043_preset_fields_parse_with_either_decimal_mark() {
        let mobile = default_preset("mobile").unwrap();
        let input = PresetInput::from_preset(Locale::Es, mobile);
        assert_eq!(input.parse(), Some(mobile));
        let mut typed = PresetInput {
            width: " 412 ".into(),
            height: "915".into(),
            dpr: "2,625".into(),
            touch: true,
        };
        assert_eq!(typed.parse().unwrap().dpr, 2.625);
        typed.dpr = "2.625".into();
        assert_eq!(typed.parse().unwrap().dpr, 2.625);
        for (width, dpr) in [("10", "2"), ("412", "9"), ("abc", "2"), ("412", "")] {
            typed.width = width.into();
            typed.dpr = dpr.into();
            assert_eq!(typed.parse(), None, "{width} {dpr}");
        }
        assert_eq!(dpr_text(Locale::Es, 2.5), "2,5");
        assert_eq!(dpr_text(Locale::En, 3.0), "3");
        assert_eq!(
            preset_summary(Locale::Es, mobile),
            "390 × 844 · DPR 3 · táctil"
        );
        let rows = parse_presets(&nautaz_protocol::PresetSet::default().view());
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[2].preset, rows[2].default);
        assert!(!rows[0].saved);
    }
}
