use super::*;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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
    /// F23 touch gesture; refs inside the gesture accept `${name}` variables.
    Touch {
        gesture: TouchGesture,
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
        #[serde(rename = "crossOriginFrames", default)]
        cross_origin_frames: bool,
        #[serde(rename = "valueMaxChars", default = "default_snapshot_value_chars")]
        value_max_chars: u32,
        /// Spec 024: `dom` (default) or `ax`.
        #[serde(default)]
        mode: SnapshotMode,
        #[serde(rename = "interactiveOnly", default)]
        interactive_only: bool,
        /// Accepts `${name}` like other refs.
        #[serde(rename = "scopeRef", default)]
        scope_ref: Option<String>,
        #[serde(default)]
        delta: bool,
        #[serde(default)]
        since: Option<String>,
        #[serde(rename = "as", default)]
        as_var: Option<String>,
    },
    /// Read-only `text`/`html`/`meta`; `scope`/`selector`/`ref` accept `${name}`.
    Text(TextQuery),
    /// Spec 024: read-only `find`; its matches (refs) can feed later steps through `as`.
    Find(FindElementsQuery),
    Html(HtmlQuery),
    Meta(MetaQuery),
    /// Spec 008: print to PDF with the plan's space and lease.
    Pdf(PdfQuery),
    /// Spec 015: Canopy tools with the plan's space and lease.
    Canopy(Box<CanopyQuery>),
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
        #[serde(rename = "hideOverlays", default)]
        hide_overlays: bool,
        #[serde(rename = "as", default)]
        as_var: Option<String>,
    },
    /// Desktop mosaic layout of the plan's space (`maximize`) or the grid (`restore`,
    /// `status`); a no-op result without the desktop UI.
    Layout {
        action: String,
        #[serde(rename = "fitViewport", default)]
        fit_viewport: Option<bool>,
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
            Self::Touch { .. } => "touch",
            Self::ScrollTo { .. } => "scrollTo",
            Self::ScrollBy { .. } => "scrollBy",
            Self::Snapshot { .. } => "snapshot",
            Self::Text(_) => "text",
            Self::Find(_) => "find",
            Self::Html(_) => "html",
            Self::Meta(_) => "meta",
            Self::Pdf(_) => "pdf",
            Self::Canopy(_) => "canopy",
            Self::Screenshot { .. } => "screenshot",
            Self::Layout { .. } => "layout",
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
            | Self::Touch { as_var, .. }
            | Self::ScrollTo { as_var, .. }
            | Self::ScrollBy { as_var, .. }
            | Self::Snapshot { as_var, .. }
            | Self::Screenshot { as_var, .. }
            | Self::Layout { as_var, .. } => as_var.as_deref(),
            Self::Text(query) => query.as_var.as_deref(),
            Self::Find(query) => query.as_var.as_deref(),
            Self::Html(query) => query.as_var.as_deref(),
            Self::Meta(query) => query.as_var.as_deref(),
            Self::Pdf(query) => query.as_var.as_deref(),
            Self::Canopy(query) => query.as_var.as_deref(),
        }
    }
    pub fn validate(&self) -> Result<(), CommandError> {
        if let Some(name) = self.as_var() {
            validate_variable_name(name)?;
        }
        let step_space = match self {
            Self::Text(query) => Some(&query.space),
            Self::Find(query) => Some(&query.space),
            Self::Html(query) => Some(&query.space),
            Self::Meta(query) => Some(&query.space),
            Self::Pdf(query) => Some(&query.space),
            Self::Canopy(query) => Some(&query.space),
            _ => None,
        };
        if step_space.is_some_and(|space| !space.is_empty()) {
            return Err(CommandError::invalid_argument(
                "plan steps use the plan's space; remove `space` from the step",
            ));
        }
        if matches!(self, Self::Pdf(query) if query.lease.is_some())
            || matches!(self, Self::Canopy(query) if query.lease.is_some())
        {
            return Err(CommandError::invalid_argument(
                "plan steps use the plan's lease; remove `lease` from the step",
            ));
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
        let placeholder = |value: &Option<String>, neutral: &str| {
            value.as_ref().map(|value| {
                if value.contains("${") {
                    neutral.to_string()
                } else {
                    value.clone()
                }
            })
        };
        match self {
            Self::Text(query) => Self::Text(TextQuery {
                scope: placeholder(&query.scope, "body"),
                reference: placeholder(&query.reference, "r1"),
                ..query.clone()
            }),
            Self::Html(query) => Self::Html(HtmlQuery {
                selector: placeholder(&query.selector, "body"),
                reference: placeholder(&query.reference, "r1"),
                ..query.clone()
            }),
            Self::Meta(query) => Self::Meta(query.clone()),
            Self::Find(query) => Self::Find(query.clone()),
            Self::Pdf(query) => Self::Pdf(query.clone()),
            Self::Canopy(query) => Self::Canopy(query.clone()),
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
            Self::Touch { gesture, as_var } => Self::Touch {
                gesture: gesture
                    .map_refs(|value| {
                        Ok(if value.contains("${") {
                            "r1".to_string()
                        } else {
                            value.to_string()
                        })
                    })
                    .unwrap_or_else(|_| gesture.clone()),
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
            Self::Snapshot { scope_ref, .. } => {
                let mut step = self.clone();
                if let Self::Snapshot {
                    scope_ref: slot, ..
                } = &mut step
                {
                    *slot = reference(scope_ref);
                }
                step
            }
            Self::Screenshot {
                mode,
                reference: value,
                revision,
                clip,
                cursor,
                format,
                min_generation,
                hide_overlays,
                as_var,
            } => Self::Screenshot {
                mode: *mode,
                reference: reference(value),
                revision: *revision,
                clip: clip.clone(),
                cursor: *cursor,
                format: format.clone(),
                min_generation: *min_generation,
                hide_overlays: *hide_overlays,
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
            Self::Layout { .. } => self.clone(),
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
            Self::Text(query) => Command::Text(TextQuery {
                space: space.to_string(),
                as_var: None,
                ..query.clone()
            }),
            Self::Find(query) => Command::Find(FindElementsQuery {
                space: space.to_string(),
                as_var: None,
                ..query.clone()
            }),
            Self::Html(query) => Command::Html(HtmlQuery {
                space: space.to_string(),
                as_var: None,
                ..query.clone()
            }),
            Self::Meta(query) => Command::Meta(MetaQuery {
                space: space.to_string(),
                as_var: None,
                ..query.clone()
            }),
            Self::Canopy(query) => Command::Canopy(Box::new(CanopyQuery {
                space: space.to_string(),
                lease: lease(),
                as_var: None,
                ..(**query).clone()
            })),
            Self::Pdf(query) => Command::Pdf(PdfQuery {
                space: space.to_string(),
                lease: lease(),
                as_var: None,
                ..query.clone()
            }),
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
            Self::Touch { gesture, .. } => Command::Touch {
                space: space.to_string(),
                gesture: gesture.clone(),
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
                cross_origin_frames,
                value_max_chars,
                mode,
                interactive_only,
                scope_ref,
                delta,
                since,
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
                cross_origin_frames: *cross_origin_frames,
                value_max_chars: *value_max_chars,
                mode: *mode,
                interactive_only: *interactive_only,
                scope_ref: scope_ref.clone(),
                delta: *delta,
                since: since.clone(),
            },
            Self::Screenshot {
                mode,
                reference,
                revision,
                clip,
                cursor,
                format,
                min_generation,
                hide_overlays,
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
                hide_overlays: *hide_overlays,
            },
            Self::Layout {
                action,
                fit_viewport,
                ..
            } => Command::Layout {
                action: action.clone(),
                space: (action == "maximize").then(|| space.to_string()),
                fit_viewport: *fit_viewport,
                lease: lease(),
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
            Self::Text(query) => Self::Text(TextQuery {
                scope: optional(&query.scope)?,
                reference: optional(&query.reference)?,
                ..query.clone()
            }),
            Self::Html(query) => Self::Html(HtmlQuery {
                selector: optional(&query.selector)?,
                reference: optional(&query.reference)?,
                ..query.clone()
            }),
            Self::Meta(query) => Self::Meta(query.clone()),
            Self::Find(query) => {
                let mut query = query.clone();
                for value in [
                    &mut query.locator.role,
                    &mut query.locator.name,
                    &mut query.locator.text,
                    &mut query.locator.selector,
                ] {
                    *value = optional(value)?;
                }
                Self::Find(query)
            }
            Self::Pdf(query) => Self::Pdf(query.clone()),
            Self::Canopy(query) => Self::Canopy(query.clone()),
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
            Self::Touch { gesture, as_var } => Self::Touch {
                gesture: gesture.map_refs(|value| interpolate(value, variables))?,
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
                scope_ref,
                ..
            } => {
                let (scope, role, filter, scope_ref) = (
                    optional(scope)?,
                    optional(role)?,
                    optional(filter)?,
                    optional(scope_ref)?,
                );
                let mut step = self.clone();
                if let Self::Snapshot {
                    scope: scope_slot,
                    role: role_slot,
                    text: text_slot,
                    scope_ref: ref_slot,
                    ..
                } = &mut step
                {
                    *scope_slot = scope;
                    *role_slot = role;
                    *text_slot = filter;
                    *ref_slot = scope_ref;
                }
                step
            }
            Self::Screenshot {
                mode,
                reference: value,
                revision,
                clip,
                cursor,
                format,
                min_generation,
                hide_overlays,
                as_var,
            } => Self::Screenshot {
                mode: *mode,
                reference: optional(value)?,
                revision: *revision,
                clip: clip.clone(),
                cursor: *cursor,
                format: format.clone(),
                min_generation: *min_generation,
                hide_overlays: *hide_overlays,
                as_var: as_var.clone(),
            },
            Self::Layout { .. } => self.clone(),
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
        WaitCondition::NetworkQuiet {
            idle_ms,
            max_inflight,
        } => WaitCondition::NetworkQuiet {
            idle_ms: *idle_ms,
            max_inflight: *max_inflight,
        },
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

/// B6: input variables whose name looks secret (`password`, `apiToken`, `secret_1`, `pin`…).
/// Their values are tracked for value-based redaction and never echoed in the result.
pub fn plan_secret_inputs(inputs: &BTreeMap<String, String>) -> Vec<&str> {
    inputs
        .iter()
        .filter(|(name, _)| sensitive_query_key(name))
        .map(|(_, value)| value.as_str())
        .collect()
}

/// B6: the `variables` object of a plan result. Variables produced by `as` are returned as
/// is; input variables with a sensitive name are returned as `[redacted]`.
pub fn plan_result_variables(
    inputs: &BTreeMap<String, String>,
    variables: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    variables
        .iter()
        .map(|(name, value)| {
            let secret_input = inputs.get(name) == Some(value) && sensitive_query_key(name);
            let shown = if secret_input {
                "[redacted]".to_string()
            } else {
                value.clone()
            };
            (name.clone(), shown)
        })
        .collect()
}
