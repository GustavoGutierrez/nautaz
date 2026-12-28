//! Spec 043-A: review groups in the window. The «Grupo responsive» toolbar button opens a
//! group of three spaces from the saved presets in one click; a bar under the toolbar shows
//! every group with its scroll and URL sync toggles (icon + text), the mode switch
//! (Sincronizado / Independiente) and «Desagrupar»; each member's panel carries a badge
//! with its preset and a «Conductor» marker on the leader; the «Viewports» settings section
//! edits the presets. Every action is the host's `group` command, run as a task with
//! `source:"ui"` (the same path an agent uses). Pure parts live in `group_model.rs`.

use crate::group_model::{self as model, GroupInfo, MemberBadge, PresetInput, PresetRow};
use crate::i18n::{Key, Locale, tr, tr_n};
use crate::shell::{Icon, tool_button};
use crate::{FAMILY_REGULAR, FAMILY_SEMIBOLD, Viewer, family, fill};
use eframe::egui::{self, FontId, Margin, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use nautaz_protocol::{CommandError, GroupQuery, Response};
use nautaz_theme as theme;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Instant;

/// Window state of the groups (the groups themselves are the host's).
#[derive(Debug, Default)]
pub(crate) struct GroupUi {
    /// Groups of the last engine view, parsed once per frame.
    pub current: Vec<GroupInfo>,
    /// What the person typed in the «Viewports» rows (preset id → fields).
    pub inputs: BTreeMap<String, PresetInput>,
    /// Rows typed in since the last apply (the engine view does not overwrite them).
    pub edited: std::collections::BTreeSet<String>,
    /// `group` tasks queued or running.
    pub busy: usize,
    pub creating: bool,
    /// Last failed action of the bar or the toolbar (shown under the bar).
    pub error: Option<String>,
    /// Last refused preset (shown in the section).
    pub preset_error: Option<String>,
}

/// What the `ui.group` hook does with the engine.
pub(crate) enum GroupHook {
    Reply(Response),
    Run(Box<GroupQuery>, String),
}

/// Cell of a «Viewports» preview (px): the largest preset fits in it.
const PREVIEW_BOX: (f32, f32) = (100.0, 78.0);

/// Spec 043-A: a proportional frame of a preset with its W×H, DPR and, for touch, a
/// fingertip mark plus the word (never the mark alone).
fn preset_preview(
    ui: &mut Ui,
    preset: nautaz_protocol::ViewportPreset,
    scale: f32,
    locale: Locale,
    palette: &theme::Theme,
) {
    let (cell, response) =
        ui.allocate_exact_size(vec2(PREVIEW_BOX.0, PREVIEW_BOX.1 + 30.0), Sense::hover());
    let (w, h) = model::preview_size(preset.width, preset.height, scale, 14.0);
    let frame = Rect::from_center_size(
        pos2(cell.center().x, cell.top() + PREVIEW_BOX.1 / 2.0),
        vec2(w, h),
    );
    let painter = ui.painter();
    painter.rect_filled(
        frame,
        egui::CornerRadius::same(3),
        fill(palette.surface_muted),
    );
    painter.rect_stroke(
        frame,
        egui::CornerRadius::same(3),
        Stroke::new(1.5_f32, fill(palette.text_muted)),
        egui::StrokeKind::Inside,
    );
    if preset.touch {
        painter.circle_stroke(
            frame.center(),
            (w.min(h) / 5.0).clamp(3.0, 9.0),
            Stroke::new(1.5_f32, fill(palette.action)),
        );
    }
    let size = format!("{}×{}", preset.width, preset.height);
    let mut detail = format!("DPR {}", model::dpr_text(locale, preset.dpr));
    if preset.touch {
        detail.push_str(" · ");
        detail.push_str(&tr(locale, Key::ViewportsTouch).to_lowercase());
    }
    let top = cell.top() + PREVIEW_BOX.1 + 2.0;
    for (i, (text, font, color)) in [
        (&size, FAMILY_SEMIBOLD, palette.text),
        (&detail, FAMILY_REGULAR, palette.text_muted),
    ]
    .into_iter()
    .enumerate()
    {
        let galley =
            painter.layout_no_wrap(text.clone(), FontId::new(11.0, family(font)), fill(color));
        painter.galley(
            pos2(
                cell.center().x - galley.size().x / 2.0,
                top + i as f32 * 13.0,
            ),
            galley,
            fill(color),
        );
    }
    let name = format!("{size} · {detail}");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &name));
}

fn small(ui: &mut Ui, text: &str, color: egui::Color32) {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .size(12.0)
                .family(family(FAMILY_REGULAR))
                .color(color),
        )
        .wrap(),
    );
}

/// Width of a member badge for `label`.
pub(crate) fn badge_width(ui: &Ui, badge: &MemberBadge, locale: Locale) -> f32 {
    let text = badge_text(badge, locale);
    let galley = ui.painter().layout_no_wrap(
        text,
        FontId::new(12.0, family(FAMILY_SEMIBOLD)),
        egui::Color32::WHITE,
    );
    galley.size().x + 30.0
}

fn badge_text(badge: &MemberBadge, locale: Locale) -> String {
    if badge.leader {
        format!("{} · {}", badge.label, tr(locale, Key::GroupLeader))
    } else {
        badge.label.clone()
    }
}

/// Draws a member badge ending at `right`: the devices glyph, the preset and, on the
/// leader, «Conductor» (with a filled outline so it is not only the word).
pub(crate) fn paint_member_badge(
    ui: &mut Ui,
    id: egui::Id,
    // Right end of the badge, vertically centered on its y.
    anchor: egui::Pos2,
    badge: &MemberBadge,
    compact: bool,
    locale: Locale,
    palette: &theme::Theme,
) -> Rect {
    let (right, mid) = (anchor.x, anchor.y);
    let width = if compact {
        24.0
    } else {
        badge_width(ui, badge, locale)
    };
    let rect = Rect::from_min_max(pos2(right - width, mid - 10.0), pos2(right, mid + 10.0));
    let painter = ui.painter();
    let radius = egui::CornerRadius::same(theme::RADIUS_CONTROL);
    let (background, border, ink) = if badge.leader {
        (palette.action, palette.action, palette.on_action)
    } else {
        (palette.surface_muted, palette.border, palette.text)
    };
    painter.rect_filled(rect, radius, fill(background));
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(1.0_f32, fill(border)),
        egui::StrokeKind::Inside,
    );
    crate::shell::paint_icon(
        painter,
        pos2(rect.left() + 12.0, mid),
        Icon::Devices,
        fill(ink),
    );
    if !compact {
        let galley = painter.layout_no_wrap(
            badge_text(badge, locale),
            FontId::new(12.0, family(FAMILY_SEMIBOLD)),
            fill(ink),
        );
        painter.galley(
            pos2(rect.left() + 23.0, mid - galley.size().y / 2.0),
            galley,
            fill(ink),
        );
    }
    let response = ui.interact(rect, id, Sense::hover());
    let name = format!("{}. {}", badge_text(badge, locale), badge.tooltip);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &name));
    response.on_hover_text(&badge.tooltip);
    rect
}

impl Viewer {
    /// Parses the groups of the engine view (once per frame).
    pub(crate) fn refresh_groups(&mut self) {
        self.groups.current = model::parse_groups(&self.engine_view.groups);
    }

    pub(crate) fn submit_group(&mut self, query: Box<GroupQuery>, reply: Option<String>) {
        self.groups.busy += 1;
        if query.action == "create" {
            self.groups.creating = true;
            self.groups.error = None;
        }
        self.submit_ui(crate::commands::UiJob::Group { query, reply });
    }

    pub(crate) fn finish_group(
        &mut self,
        query: Box<GroupQuery>,
        reply: Option<String>,
        result: Result<Value, CommandError>,
        took_ms: f64,
    ) {
        let locale = self.prefs.locale();
        let data = &mut self.groups;
        data.busy = data.busy.saturating_sub(1);
        match query.action.as_str() {
            "create" => {
                data.creating = false;
                match &result {
                    Ok(value) => {
                        data.error = None;
                        // The new leader is selected, so the inspector follows the group.
                        if let Some(leader) = value["group"]["leader"].as_str() {
                            self.view.selected = Some(leader.to_owned());
                        }
                    }
                    Err(error) => data.error = Some(tr_n(locale, Key::GroupError, &error.message)),
                }
            }
            "setPreset" | "resetPresets" => match &result {
                Ok(_) => {
                    data.preset_error = None;
                    match query.id.as_deref() {
                        Some(id) => {
                            data.edited.remove(id);
                        }
                        None => data.edited.clear(),
                    }
                }
                Err(error) => data.preset_error = Some(error.message.clone()),
            },
            _ => {
                data.error = result.as_ref().err().map(|e| e.message.clone());
            }
        }
        self.flush_free();
        self.refresh_groups();
        self.sync_preset_inputs();
        match reply {
            Some(id) => {
                let section = self.group_report();
                let result = match result {
                    Ok(mut value) => {
                        if let Some(object) = value.as_object_mut() {
                            object.insert("section".into(), section);
                        }
                        Ok(value)
                    }
                    Err(error) => {
                        let mut details = error.details.clone().unwrap_or_else(|| json!({}));
                        if details.is_object() {
                            details["section"] = section;
                        }
                        Err(error.with_details(details))
                    }
                };
                let mut response = nautaz_protocol::respond(id, Instant::now(), result);
                response.duration_ms = took_ms;
                if let Ok(line) = serde_json::to_string(&response) {
                    println!("{line}");
                }
            }
            None => {
                if let Err(error) = &result {
                    eprintln!("nautaz desktop: group: {}", error.code);
                }
            }
        }
    }

    /// Rows not being edited show the effective presets.
    pub(crate) fn sync_preset_inputs(&mut self) {
        let locale = self.prefs.locale();
        for row in model::parse_presets(&self.engine_view.presets) {
            if !self.groups.edited.contains(&row.id) {
                self.groups
                    .inputs
                    .insert(row.id.clone(), PresetInput::from_preset(locale, row.preset));
            }
        }
    }

    /// The «Grupo responsive» toolbar button (disabled, with the reason, when the three
    /// spaces do not fit).
    pub(crate) fn group_create_button(
        &mut self,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
        open: usize,
    ) {
        let room = model::one_click_room(open);
        let missing = self.engine_missing(locale);
        let enabled = room.is_ok() && !self.groups.creating && missing.is_none();
        let tooltip = match room {
            _ if missing.is_some() => missing.unwrap_or_default().to_owned(),
            _ if self.groups.creating => tr(locale, Key::GroupCreating).to_owned(),
            Ok(()) => tr(locale, Key::GroupCreateTooltip).to_owned(),
            Err(close) => tr_n(locale, Key::GroupCreateNoRoom, close),
        };
        if tool_button(
            ui,
            Some(Icon::Devices),
            tr(locale, Key::GroupCreate),
            false,
            enabled,
            &tooltip,
            palette,
            false,
        )
        .clicked()
            && enabled
        {
            self.submit_group(model::create_query(), None);
        }
    }

    /// One row per group under the toolbar: name, sync toggles, mode, ungroup.
    pub(crate) fn group_bar(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let groups = self.groups.current.clone();
        if groups.is_empty() && self.groups.error.is_none() {
            return;
        }
        let busy = self.groups.busy > 0;
        let mut queries: Vec<Box<GroupQuery>> = Vec::new();
        for group in &groups {
            egui::Frame::new()
                .fill(fill(palette.surface))
                .stroke(Stroke::new(1.0_f32, fill(palette.border)))
                .corner_radius(egui::CornerRadius::same(theme::RADIUS_CONTROL))
                .inner_margin(Margin::symmetric(8, 2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.x = 4.0;
                        crate::shell::paint_icon(
                            ui.painter(),
                            ui.cursor().min + vec2(8.0, 14.0),
                            Icon::Devices,
                            fill(palette.text),
                        );
                        ui.add_space(20.0);
                        ui.label(
                            RichText::new(format!(
                                "{} {} · {}",
                                tr(locale, Key::GroupLabel),
                                group.id,
                                group.display_name(locale)
                            ))
                            .size(13.0)
                            .family(family(FAMILY_SEMIBOLD))
                            .color(fill(palette.text)),
                        );
                        ui.add_space(8.0);
                        let (scroll_icon, scroll_key) = if group.scroll {
                            (Icon::Linked, Key::GroupScrollOn)
                        } else {
                            (Icon::Unlinked, Key::GroupScrollOff)
                        };
                        if tool_button(
                            ui,
                            Some(scroll_icon),
                            tr(locale, scroll_key),
                            group.scroll,
                            !busy,
                            tr(locale, Key::GroupScrollTooltip),
                            palette,
                            false,
                        )
                        .clicked()
                            && !busy
                        {
                            queries.push(model::sync_query(&group.id, Some(!group.scroll), None));
                        }
                        let (nav_icon, nav_key) = if group.navigation {
                            (Icon::Linked, Key::GroupNavOn)
                        } else {
                            (Icon::Unlinked, Key::GroupNavOff)
                        };
                        if tool_button(
                            ui,
                            Some(nav_icon),
                            tr(locale, nav_key),
                            group.navigation,
                            !busy,
                            tr(locale, Key::GroupNavTooltip),
                            palette,
                            false,
                        )
                        .clicked()
                            && !busy
                        {
                            queries.push(model::sync_query(
                                &group.id,
                                None,
                                Some(!group.navigation),
                            ));
                        }
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(tr(locale, Key::GroupMode))
                                .size(12.0)
                                .color(fill(palette.text_muted)),
                        )
                        .on_hover_text(tr(locale, Key::GroupModeTooltip));
                        for (synced, key) in [
                            (false, Key::GroupModeIndependent),
                            (true, Key::GroupModeSynced),
                        ] {
                            let selected = if synced {
                                group.synced()
                            } else {
                                !group.scroll && !group.navigation
                            };
                            if tool_button(
                                ui,
                                None,
                                tr(locale, key),
                                selected,
                                !busy,
                                tr(locale, Key::GroupModeTooltip),
                                palette,
                                false,
                            )
                            .clicked()
                                && !busy
                                && !selected
                            {
                                queries.push(model::mode_query(&group.id, synced));
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if tool_button(
                                ui,
                                None,
                                tr(locale, Key::GroupDissolve),
                                false,
                                !busy,
                                tr(locale, Key::GroupDissolveTooltip),
                                palette,
                                false,
                            )
                            .clicked()
                                && !busy
                            {
                                queries.push(model::dissolve_query(&group.id));
                            }
                        });
                    });
                });
            ui.add_space(4.0);
        }
        if let Some(error) = self.groups.error.clone() {
            small(ui, &error, fill(palette.danger));
        }
        for query in queries {
            self.submit_group(query, None);
        }
    }

    /// Settings «Viewports»: the three presets, editable, with «Aplicar»/«Restablecer».
    pub(crate) fn viewports_section(
        &mut self,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let muted = fill(palette.text_muted);
        small(ui, tr(locale, Key::ViewportsIntro), muted);
        let rows = model::parse_presets(&self.engine_view.presets);
        if self.groups.inputs.len() < rows.len() {
            self.sync_preset_inputs();
        }
        let busy = self.groups.busy > 0;
        let mut queries: Vec<Box<GroupQuery>> = Vec::new();
        // Spec 043-A: one scale for every preview (the typed values when they are valid).
        let shown: Vec<nautaz_protocol::ViewportPreset> = rows
            .iter()
            .map(|row| {
                self.groups
                    .inputs
                    .get(&row.id)
                    .and_then(PresetInput::parse)
                    .unwrap_or(row.preset)
            })
            .collect();
        let sizes: Vec<(u32, u32)> = shown.iter().map(|p| (p.width, p.height)).collect();
        let scale = model::preview_scale(&sizes, PREVIEW_BOX.0, PREVIEW_BOX.1);
        for (row, preset) in rows.iter().zip(shown) {
            ui.add_space(10.0);
            crate::prefs_ui::row_divider(ui, palette);
            ui.add_space(6.0);
            ui.horizontal_top(|ui| {
                preset_preview(ui, preset, scale, locale, palette);
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    self.preset_row(ui, row, locale, palette, busy, &mut queries);
                });
            });
        }
        if let Some(error) = self.groups.preset_error.clone() {
            small(ui, &error, fill(palette.danger));
        }
        ui.add_space(10.0);
        let any_saved = rows.iter().any(|row| row.saved);
        let tip = if any_saved {
            tr(locale, Key::ViewportsResetTooltip)
        } else {
            tr(locale, Key::ViewportsResetNothing)
        };
        if tool_button(
            ui,
            None,
            tr(locale, Key::ArtifactsReset),
            false,
            any_saved && !busy,
            tip,
            palette,
            false,
        )
        .clicked()
            && any_saved
            && !busy
        {
            self.groups.edited.clear();
            queries.push(model::reset_presets_query());
        }
        for query in queries {
            self.submit_group(query, None);
        }
    }

    // The queries travel boxed in `UiJob::Group`; building them boxed avoids a move later.
    #[allow(clippy::vec_box)]
    fn preset_row(
        &mut self,
        ui: &mut Ui,
        row: &PresetRow,
        locale: Locale,
        palette: &theme::Theme,
        busy: bool,
        queries: &mut Vec<Box<GroupQuery>>,
    ) {
        let name = model::preset_name(locale, &row.id).unwrap_or(&row.id);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(name)
                    .size(14.0)
                    .family(family(FAMILY_SEMIBOLD))
                    .color(fill(palette.text)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let text = if row.saved {
                    format!(
                        "{} · {}",
                        tr(locale, Key::ViewportsSaved),
                        tr_n(
                            locale,
                            Key::ViewportsDefault,
                            model::preset_summary(locale, row.default)
                        )
                    )
                } else {
                    tr_n(
                        locale,
                        Key::ViewportsDefault,
                        model::preset_summary(locale, row.default),
                    )
                };
                ui.label(
                    RichText::new(text)
                        .size(11.0)
                        .family(family(FAMILY_REGULAR))
                        .color(fill(palette.text_muted)),
                );
            });
        });
        let mut input = self
            .groups
            .inputs
            .get(&row.id)
            .cloned()
            .unwrap_or_else(|| PresetInput::from_preset(locale, row.preset));
        let mut changed = false;
        let mut enter = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (key, field, width) in [
                (Key::ViewportsWidth, 0, 64.0),
                (Key::ViewportsHeight, 1, 64.0),
                (Key::ViewportsDpr, 2, 52.0),
            ] {
                ui.label(
                    RichText::new(tr(locale, key))
                        .size(12.0)
                        .color(fill(palette.text_muted)),
                );
                let text = match field {
                    0 => &mut input.width,
                    1 => &mut input.height,
                    _ => &mut input.dpr,
                };
                let response = ui.add(
                    egui::TextEdit::singleline(text)
                        .id_salt(("viewport-preset", row.id.as_str(), field))
                        .desired_width(width)
                        .margin(Margin::symmetric(6, 4)),
                );
                changed |= response.changed();
                enter |= response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            }
            changed |= ui
                .checkbox(&mut input.touch, tr(locale, Key::ViewportsTouch))
                .changed();
            let parsed = input.parse();
            let differs = parsed.is_some_and(|preset| preset != row.preset);
            let apply = tool_button(
                ui,
                None,
                tr(locale, Key::ArtifactsApply),
                false,
                differs && !busy,
                tr(locale, Key::ViewportsApplyTooltip),
                palette,
                true,
            )
            .clicked()
                || enter;
            if apply
                && !busy
                && let Some(preset) = parsed
                && preset != row.preset
            {
                queries.push(model::set_preset_query(&row.id, preset));
            }
        });
        if input.parse().is_none() {
            small(ui, tr(locale, Key::ViewportsInvalid), fill(palette.danger));
        }
        if changed {
            self.groups.edited.insert(row.id.clone());
        }
        self.groups.inputs.insert(row.id.clone(), input);
    }

    /// State reported by the `ui.group` hook.
    pub(crate) fn group_report(&self) -> Value {
        let locale = self.prefs.locale();
        let open = self.engine_view.surfaces.len();
        json!({
            "groups": self.groups.current.iter().map(|group| json!({
                "id": group.id,
                "name": group.display_name(locale),
                "leader": group.leader,
                "members": group.members.iter().map(|m| json!({
                    "space": m.space,
                    "label": model::member_label(locale, m),
                    "leader": m.leader,
                    "viewport": [m.width, m.height],
                })).collect::<Vec<_>>(),
                "scroll": group.scroll,
                "navigation": group.navigation,
                "mode": if group.synced() { "synced" } else if !group.scroll && !group.navigation { "independent" } else { "mixed" },
            })).collect::<Vec<_>>(),
            "create": {
                "enabled": model::one_click_room(open).is_ok() && !self.groups.creating,
                "closeToFit": model::one_click_room(open).err(),
                "open": open,
            },
            "presets": self.engine_view.presets,
            "inputs": self.groups.inputs.iter().map(|(id, input)| (id.clone(), json!({
                "width": input.width, "height": input.height, "dpr": input.dpr, "touch": input.touch,
                "valid": input.parse().is_some(),
            }))).collect::<serde_json::Map<_, _>>(),
            "preview": {
                "scale": model::preview_scale(
                    &model::parse_presets(&self.engine_view.presets)
                        .iter()
                        .map(|r| (r.preset.width, r.preset.height))
                        .collect::<Vec<_>>(),
                    PREVIEW_BOX.0,
                    PREVIEW_BOX.1,
                ),
                "box": [PREVIEW_BOX.0, PREVIEW_BOX.1],
            },
            "busy": self.groups.busy,
            "error": self.groups.error,
            "presetError": self.groups.preset_error,
        })
    }

    /// Desktop-only stdin hook for tests (not protocol): `{"method":"ui.group","params":
    /// {...}}`. `{}` reports the groups, the toolbar button and the presets; `{create:true}`
    /// presses «Grupo responsive» (refused with `GROUP_NO_ROOM` and how many spaces to
    /// close while the button is disabled); `{sync:{group, scroll?, navigation?}}` presses a
    /// toggle; `{mode:{group, synced}}` the mode switch; `{dissolve:group}` «Desagrupar»;
    /// `{preset:{id, width, height, dpr, touch}}` types a «Viewports» row and presses
    /// «Aplicar» (invalid values are refused like the row does); `{resetPresets:true}`
    /// presses «Restablecer». Actions run as tasks with `source:"ui"`; the reply is the
    /// `group` result plus `section` (this report).
    pub(crate) fn ui_group_command(&mut self, line: &[u8], start: Instant) -> Option<GroupHook> {
        let value: Value = serde_json::from_slice(line).ok()?;
        if value.get("method")?.as_str()? != "ui.group" {
            return None;
        }
        let id = value
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("invalid")
            .to_owned();
        let params = value.get("params").cloned().unwrap_or_default();
        self.flush_free();
        self.refresh_groups();
        self.sync_preset_inputs();
        let reply = |id: String, result: Result<Value, CommandError>| {
            Some(GroupHook::Reply(nautaz_protocol::respond(
                id, start, result,
            )))
        };
        let invalid = |id: String, message: &str| {
            reply(id, Err(CommandError::invalid_argument(message.to_owned())))
        };
        let run = |this: &mut Viewer, query: Box<GroupQuery>, id: String| {
            this.groups.busy += 1;
            if query.action == "create" {
                this.groups.creating = true;
                this.groups.error = None;
            }
            Some(GroupHook::Run(query, id))
        };
        if params.get("create").and_then(Value::as_bool) == Some(true) {
            // Same refusal as the disabled button.
            if let Some(why) = self.engine_missing(self.prefs.locale()) {
                return reply(id, Err(CommandError::new("ENGINE_NOT_INSTALLED", why)));
            }
            let open = self.engine_view.surfaces.len();
            if let Err(close) = model::one_click_room(open) {
                return reply(
                    id,
                    Err(CommandError::new(
                        "GROUP_NO_ROOM",
                        tr_n(self.prefs.locale(), Key::GroupCreateNoRoom, close),
                    )
                    .with_details(json!({"closeToFit": close, "section": self.group_report()}))),
                );
            }
            return run(self, model::create_query(), id);
        }
        if let Some(sync) = params.get("sync") {
            let Some(group) = sync.get("group").and_then(Value::as_str) else {
                return invalid(id, "sync.group must be a group id");
            };
            let scroll = sync.get("scroll").and_then(Value::as_bool);
            let navigation = sync.get("navigation").and_then(Value::as_bool);
            if scroll.is_none() && navigation.is_none() {
                return invalid(id, "sync needs scroll or navigation");
            }
            return run(self, model::sync_query(group, scroll, navigation), id);
        }
        if let Some(mode) = params.get("mode") {
            let (Some(group), Some(synced)) = (
                mode.get("group").and_then(Value::as_str),
                mode.get("synced").and_then(Value::as_bool),
            ) else {
                return invalid(id, "mode needs group and synced");
            };
            return run(self, model::mode_query(group, synced), id);
        }
        if let Some(group) = params.get("dissolve").and_then(Value::as_str) {
            return run(self, model::dissolve_query(group), id);
        }
        if let Some(preset) = params.get("preset") {
            let Some(preset_id) = preset.get("id").and_then(Value::as_str) else {
                return invalid(id, "preset.id must be mobile, tablet or desktop");
            };
            if !model::preset_ids().contains(&preset_id) {
                return invalid(id, "preset.id must be mobile, tablet or desktop");
            }
            let text = |key: &str| match preset.get(key) {
                Some(Value::String(s)) => s.clone(),
                Some(other) => other.to_string(),
                None => String::new(),
            };
            // As a person would: type the fields, then press «Aplicar».
            let input = PresetInput {
                width: text("width"),
                height: text("height"),
                dpr: text("dpr"),
                touch: preset
                    .get("touch")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            };
            let parsed = input.parse();
            self.groups.inputs.insert(preset_id.to_owned(), input);
            self.groups.edited.insert(preset_id.to_owned());
            return match parsed {
                Some(values) => run(self, model::set_preset_query(preset_id, values), id),
                None => reply(
                    id,
                    Err(CommandError::invalid_argument(
                        tr(self.prefs.locale(), Key::ViewportsInvalid).to_owned(),
                    )
                    .with_details(json!({"section": self.group_report()}))),
                ),
            };
        }
        if params.get("resetPresets").and_then(Value::as_bool) == Some(true) {
            self.groups.edited.clear();
            return run(self, model::reset_presets_query(), id);
        }
        reply(id, Ok(json!({"section": self.group_report()})))
    }
}
