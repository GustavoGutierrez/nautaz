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
        /// Spec 041 R3: target by the shared locator instead of `ref`/`x`,`y`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        locator: Option<Locator>,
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
        /// Absent when the value comes from a stored `credential` (spec 052).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// Spec 052 (C11): write a value of this stored credential (never a raw one).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        credential: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        field: Option<CredentialField>,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        #[serde(default)]
        revision: Option<u64>,
        #[serde(rename = "as", default)]
        as_var: Option<String>,
    },
    /// Spec 052 (C11): sign in with a stored credential by name, with the plan's space and
    /// lease (`policy credentials` must be `allow`). The name is never interpolated.
    Login {
        credential: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        verify: Option<bool>,
        #[serde(rename = "timeoutMs", default, skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u64>,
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
        /// Spec 041 R3: target by the shared locator instead of `ref`/`x`,`y`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        locator: Option<Locator>,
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
        /// Spec 041 R3: target by the shared locator instead of `ref`/`x`,`y`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        locator: Option<Locator>,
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
    /// Spec 023: one read-only assertion; texts, names, selectors and refs accept `${name}`.
    Expect(Box<ExpectQuery>),
    /// Spec 043 R06 (043-C): read-only `audit`; with `assert:true` a failing rule fails the
    /// step (`EXPECT_FAILED`). The scope's role/name/text/selector accept `${name}`.
    Audit(Box<AuditQuery>),
    /// Spec 051 (I04/I06): read-only `insights`; `save`/`against` compare two readings
    /// of the same run (before/after a fix). No `heap` step: a snapshot holds every string
    /// of the page and needs the user's policy, so it stays an explicit command.
    Insights(Box<InsightsQuery>),
    /// Spec 027: restricted `evaluate` with the plan's space and lease. Only with the plan's
    /// `allowEvaluate:true`; the code is never interpolated (`${}` is JavaScript syntax).
    Evaluate(Box<EvaluateQuery>),
    /// Spec 032 (D5 of 026): `route` add/remove/clear with the plan's space and lease;
    /// `${name}` in the rule's `url` and header values (never in bodies).
    Route(Box<RouteQuery>),
    /// Spec 032 (D5 of 026): `emulation` with the plan's space and lease.
    Emulation(Box<EmulationStep>),
    /// Spec 053 (H09): hand the space to a person. The host makes the request and stops
    /// the plan here with `PLAN_HANDOFF` and the remaining steps, to run after the wait.
    Handoff {
        reason: String,
        #[serde(rename = "allowHeadless", default)]
        allow_headless: bool,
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
            Self::Login { .. } => "login",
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
            Self::Expect(_) => "expect",
            Self::Audit(_) => "audit",
            Self::Insights(_) => "insights",
            Self::Evaluate(_) => "evaluate",
            Self::Route(_) => "route",
            Self::Emulation(_) => "emulation",
            Self::Handoff { .. } => "handoff",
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
            | Self::Login { as_var, .. }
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
            Self::Expect(query) => query.as_var.as_deref(),
            Self::Audit(query) => query.as_var.as_deref(),
            Self::Insights(query) => query.as_var.as_deref(),
            Self::Evaluate(query) => query.as_var.as_deref(),
            Self::Route(_) | Self::Handoff { .. } => None,
            Self::Emulation(step) => step.as_var.as_deref(),
        }
    }
    pub fn validate(&self) -> Result<(), CommandError> {
        if let Some(name) = self.as_var() {
            validate_variable_name(name)?;
        }
        // Spec 053: a plan never waits for a person; its `handoff` step ends it instead.
        if matches!(self, Self::Wait { condition, .. } if matches!(condition, WaitCondition::Handoff))
        {
            return Err(CommandError::invalid_argument(
                "a plan cannot wait for a handoff: use a handoff step, which ends the plan with PLAN_HANDOFF",
            ));
        }
        let step_space = match self {
            Self::Text(query) => Some(&query.space),
            Self::Find(query) => Some(&query.space),
            Self::Html(query) => Some(&query.space),
            Self::Meta(query) => Some(&query.space),
            Self::Pdf(query) => Some(&query.space),
            Self::Canopy(query) => Some(&query.space),
            Self::Expect(query) => Some(&query.space),
            Self::Audit(query) => Some(&query.space),
            Self::Insights(query) => Some(&query.space),
            Self::Evaluate(query) => Some(&query.space),
            Self::Route(query) => Some(&query.space),
            _ => None,
        };
        if step_space.is_some_and(|space| !space.is_empty()) {
            return Err(CommandError::invalid_argument(
                "plan steps use the plan's space; remove `space` from the step",
            ));
        }
        if matches!(self, Self::Pdf(query) if query.lease.is_some())
            || matches!(self, Self::Canopy(query) if query.lease.is_some())
            || matches!(self, Self::Expect(query) if query.lease.is_some())
            || matches!(self, Self::Evaluate(query) if query.lease.is_some())
            || matches!(self, Self::Route(query) if query.lease.is_some())
        {
            return Err(CommandError::invalid_argument(
                "plan steps use the plan's lease; remove `lease` from the step",
            ));
        }
        if let Self::Route(query) = self
            && !matches!(query.action.as_str(), "add" | "remove" | "clear")
        {
            return Err(CommandError::invalid_argument(
                "route plan steps are add, remove or clear; read rules with the route command",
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
            Self::Expect(query) => Self::Expect(Box::new(neutralize_expect(query))),
            Self::Audit(query) => {
                let mut query = query.clone();
                if let Some(scope) = query.scope.as_mut() {
                    for (value, neutral) in [
                        (&mut scope.role, "button"),
                        (&mut scope.name, "x"),
                        (&mut scope.text, "x"),
                        (&mut scope.selector, "body"),
                    ] {
                        *value = placeholder(value, neutral);
                    }
                    scope.reference = reference(&scope.reference);
                }
                Self::Audit(query)
            }
            Self::Insights(query) => Self::Insights(query.clone()),
            Self::Evaluate(query) => Self::Evaluate(query.clone()),
            Self::Route(query) => Self::Route(Box::new(
                map_route_strings(
                    query,
                    &mut |value| {
                        Ok(if value.contains("${") {
                            String::new()
                        } else {
                            value.to_string()
                        })
                    },
                    true,
                )
                .expect("neutral values never fail"),
            )),
            Self::Emulation(step) => Self::Emulation(step.clone()),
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
                locator,
            } => Self::Click {
                x: *x,
                y: *y,
                reference: reference(value),
                revision: *revision,
                button: *button,
                click_count: *click_count,
                modifiers: *modifiers,
                as_var: as_var.clone(),
                locator: locator.as_ref().map(Locator::neutralized),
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
                credential,
                field,
                reference: value,
                revision,
                as_var,
            } => Self::Fill {
                text: text.clone(),
                credential: credential.clone(),
                field: *field,
                reference: reference(value),
                revision: *revision,
                as_var: as_var.clone(),
            },
            Self::Login { .. } => self.clone(),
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
                locator,
            } => Self::Hover {
                x: *x,
                y: *y,
                reference: reference(value),
                revision: *revision,
                as_var: as_var.clone(),
                locator: locator.as_ref().map(Locator::neutralized),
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
                locator,
            } => Self::ScrollTo {
                x: *x,
                y: *y,
                reference: reference(value),
                edge: *edge,
                revision: *revision,
                as_var: as_var.clone(),
                locator: locator.as_ref().map(Locator::neutralized),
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
            Self::Layout { .. } | Self::Handoff { .. } => self.clone(),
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
            Self::Audit(query) => Command::Audit(Box::new(AuditQuery {
                space: space.to_string(),
                as_var: None,
                ..(**query).clone()
            })),
            Self::Insights(query) => Command::Insights(Box::new(InsightsQuery {
                space: space.to_string(),
                as_var: None,
                ..(**query).clone()
            })),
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
            Self::Evaluate(query) => Command::Evaluate(Box::new(EvaluateQuery {
                space: space.to_string(),
                lease: lease(),
                as_var: None,
                ..(**query).clone()
            })),
            Self::Route(query) => Command::Route(Box::new(RouteQuery {
                space: space.to_string(),
                lease: lease(),
                ..(**query).clone()
            })),
            Self::Emulation(step) => {
                let step = (**step).clone();
                Command::Emulation {
                    space: space.to_string(),
                    dpr: step.dpr,
                    user_agent: step.user_agent,
                    accept_language: step.accept_language,
                    timezone: step.timezone,
                    color_scheme: step.color_scheme,
                    reduced_motion: step.reduced_motion,
                    touch: step.touch,
                    forced_colors: step.forced_colors,
                    contrast: step.contrast,
                    reduced_transparency: step.reduced_transparency,
                    vision_deficiency: step.vision_deficiency,
                    clear: step.clear,
                    network: step.network,
                    cpu_throttling: step.cpu_throttling,
                    geolocation: step.geolocation,
                    permissions: step.permissions,
                    reset: step.reset,
                    lease: lease(),
                }
            }
            Self::Expect(query) => {
                let timeout_ms = effective_wait_timeout(query.timeout_ms, remaining_ms)
                    .ok_or_else(|| CommandError::plan_timeout(0, remaining_ms))?;
                Command::Expect(Box::new(ExpectQuery {
                    space: space.to_string(),
                    lease: query.requires_lease().then(lease).flatten(),
                    as_var: None,
                    timeout_ms: Some(timeout_ms),
                    ..(**query).clone()
                }))
            }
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
                locator,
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
                locator: locator.clone(),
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
                credential,
                field,
                reference,
                revision,
                ..
            } => Command::Fill {
                space: space.to_string(),
                text: text.clone(),
                credential: credential.clone(),
                field: *field,
                reference: reference.clone(),
                revision: *revision,
                lease: lease(),
            },
            Self::Login {
                credential,
                verify,
                timeout_ms,
                ..
            } => Command::Login(Box::new(LoginQuery {
                space: space.to_string(),
                credential: credential.clone(),
                lease: lease(),
                verify: *verify,
                timeout_ms: *timeout_ms,
            })),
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
                locator,
                ..
            } => Command::Hover {
                space: space.to_string(),
                x: *x,
                y: *y,
                reference: reference.clone(),
                revision: *revision,
                lease: lease(),
                locator: locator.clone(),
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
                locator,
                ..
            } => Command::ScrollTo {
                space: space.to_string(),
                x: *x,
                y: *y,
                reference: reference.clone(),
                edge: *edge,
                revision: *revision,
                lease: lease(),
                locator: locator.clone(),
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
            Self::Handoff {
                reason,
                allow_headless,
            } => Command::Handoff(Box::new(HandoffQuery {
                space: space.to_string(),
                action: HandoffAction::Request,
                reason: Some(reason.clone()),
                allow_headless: *allow_headless,
                lease: lease(),
            })),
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
            Self::Expect(query) => Self::Expect(Box::new(interpolate_expect(query, variables)?)),
            Self::Audit(query) => {
                let mut query = query.clone();
                if let Some(scope) = query.scope.as_mut() {
                    for value in [
                        &mut scope.reference,
                        &mut scope.role,
                        &mut scope.name,
                        &mut scope.text,
                        &mut scope.selector,
                    ] {
                        *value = optional(value)?;
                    }
                }
                Self::Audit(query)
            }
            Self::Insights(query) => Self::Insights(query.clone()),
            Self::Evaluate(query) => Self::Evaluate(query.clone()),
            Self::Route(query) => Self::Route(Box::new(map_route_strings(
                query,
                &mut |value| interpolate(value, variables),
                false,
            )?)),
            Self::Emulation(step) => Self::Emulation(step.clone()),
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
                locator,
            } => Self::Click {
                x: *x,
                y: *y,
                reference: optional(reference)?,
                revision: *revision,
                button: *button,
                click_count: *click_count,
                modifiers: *modifiers,
                as_var: as_var.clone(),
                locator: locator
                    .as_ref()
                    .map(|locator| locator.interpolate(variables))
                    .transpose()?,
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
                credential,
                field,
                reference,
                revision,
                as_var,
            } => Self::Fill {
                text: value.as_ref().map(text).transpose()?,
                credential: credential.clone(),
                field: *field,
                reference: optional(reference)?,
                revision: *revision,
                as_var: as_var.clone(),
            },
            Self::Login { .. } => self.clone(),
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
                locator,
            } => Self::Hover {
                x: *x,
                y: *y,
                reference: optional(reference)?,
                revision: *revision,
                as_var: as_var.clone(),
                locator: locator
                    .as_ref()
                    .map(|locator| locator.interpolate(variables))
                    .transpose()?,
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
                locator,
            } => Self::ScrollTo {
                x: *x,
                y: *y,
                reference: optional(reference)?,
                edge: *edge,
                revision: *revision,
                as_var: as_var.clone(),
                locator: locator
                    .as_ref()
                    .map(|locator| locator.interpolate(variables))
                    .transpose()?,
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
            Self::Handoff {
                reason,
                allow_headless,
            } => Self::Handoff {
                reason: text(reason)?,
                allow_headless: *allow_headless,
            },
        })
    }
}

fn neutral(value: &str, with: &str) -> String {
    if value.contains("${") {
        with.to_string()
    } else {
        value.to_string()
    }
}

fn map_expect(
    query: &ExpectQuery,
    text: &dyn Fn(&str, &str) -> Result<String, CommandError>,
    locator: &dyn Fn(&Locator) -> Result<Locator, CommandError>,
) -> Result<ExpectQuery, CommandError> {
    let optional = |value: &Option<String>, with: &str| -> Result<Option<String>, CommandError> {
        value.as_deref().map(|value| text(value, with)).transpose()
    };
    let assertion = match &query.assertion {
        Assertion::Text {
            text: expected,
            mode,
            ignore_case,
            locator: element,
        } => Assertion::Text {
            text: text(expected, "text")?,
            mode: *mode,
            ignore_case: *ignore_case,
            locator: element.as_ref().map(locator).transpose()?,
        },
        Assertion::Url { url, mode } => Assertion::Url {
            url: text(url, "http://placeholder")?,
            mode: *mode,
        },
        Assertion::Title { title, mode } => Assertion::Title {
            title: text(title, "title")?,
            mode: *mode,
        },
        Assertion::Count {
            locator: element,
            equals,
            min,
            max,
        } => Assertion::Count {
            locator: locator(element)?,
            equals: *equals,
            min: *min,
            max: *max,
        },
        Assertion::State {
            locator: element,
            state,
        } => Assertion::State {
            locator: locator(element)?,
            state: *state,
        },
        Assertion::Value {
            locator: element,
            value,
            mode,
        } => Assertion::Value {
            locator: locator(element)?,
            value: text(value, "value")?,
            mode: *mode,
        },
        Assertion::Attribute {
            locator: element,
            name,
            value,
            mode,
        } => Assertion::Attribute {
            locator: locator(element)?,
            name: text(name, "name")?,
            value: optional(value, "value")?,
            mode: *mode,
        },
        Assertion::Screenshot {
            baseline,
            mode,
            reference,
            revision,
            clip,
            threshold,
            max_diff_pixels,
            max_diff_ratio,
            mask,
            update_baseline,
            ignore_antialiasing,
        } => Assertion::Screenshot {
            baseline: text(baseline, "baseline")?,
            mode: *mode,
            reference: optional(reference, "r1")?,
            revision: *revision,
            clip: clip.clone(),
            threshold: *threshold,
            max_diff_pixels: *max_diff_pixels,
            max_diff_ratio: *max_diff_ratio,
            mask: mask
                .iter()
                .map(|area| {
                    Ok(MaskArea {
                        reference: optional(&area.reference, "r1")?,
                        ..area.clone()
                    })
                })
                .collect::<Result<Vec<_>, CommandError>>()?,
            update_baseline: *update_baseline,
            ignore_antialiasing: *ignore_antialiasing,
        },
    };
    Ok(ExpectQuery {
        assertion,
        ..query.clone()
    })
}

fn neutralize_expect(query: &ExpectQuery) -> ExpectQuery {
    map_expect(query, &|value, with| Ok(neutral(value, with)), &|locator| {
        Ok(locator.neutralized())
    })
    .unwrap_or_else(|_| query.clone())
}

fn interpolate_expect(
    query: &ExpectQuery,
    variables: &BTreeMap<String, String>,
) -> Result<ExpectQuery, CommandError> {
    map_expect(
        query,
        &|value, _| interpolate(value, variables),
        &|locator| locator.interpolate(variables),
    )
}

/// Spec 032: the `emulation` fields of a plan step (the plan supplies space and lease).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EmulationStep {
    #[serde(default)]
    pub dpr: Option<f64>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub accept_language: Option<String>,
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(default)]
    pub color_scheme: Option<String>,
    #[serde(default)]
    pub reduced_motion: Option<String>,
    #[serde(default)]
    pub touch: Option<bool>,
    /// Spec 043 R05: review simulations.
    #[serde(default)]
    pub forced_colors: Option<String>,
    #[serde(default)]
    pub contrast: Option<String>,
    #[serde(default)]
    pub reduced_transparency: Option<String>,
    #[serde(default)]
    pub vision_deficiency: Option<String>,
    #[serde(default)]
    pub clear: Vec<String>,
    #[serde(default)]
    pub network: Option<NetworkSpec>,
    #[serde(default)]
    pub cpu_throttling: Option<f64>,
    #[serde(default)]
    pub geolocation: Option<Geolocation>,
    #[serde(default)]
    pub permissions: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub reset: bool,
    #[serde(rename = "as", default)]
    pub as_var: Option<String>,
}

/// Spec 032: apply `map` to the strings of a route step that accept `${name}`: the rule's
/// `url` and every header value (`fulfill`/`continue`). Bodies and regexes are left as
/// they are. `neutral` replaces placeholders for static validation (`url` becomes `*`).
fn map_route_strings(
    query: &RouteQuery,
    map: &mut dyn FnMut(&str) -> Result<String, CommandError>,
    neutral: bool,
) -> Result<RouteQuery, CommandError> {
    let mut query = query.clone();
    if let Some(rule) = query.rule.as_mut() {
        if let Some(url) = rule.url.as_mut() {
            let mapped = map(url)?;
            *url = if neutral && mapped.is_empty() {
                "*".to_string()
            } else {
                mapped
            };
        }
        let headers = rule
            .fulfill
            .as_mut()
            .map(|fulfill| &mut fulfill.headers)
            .into_iter()
            .chain(rule.continue_with.as_mut().map(|next| &mut next.headers));
        for headers in headers {
            for value in headers.values_mut() {
                let mapped = map(value)?;
                *value = if neutral && mapped.is_empty() {
                    "x".to_string()
                } else {
                    mapped
                };
            }
        }
    }
    Ok(query)
}

/// Whether a plan step may change page or space state (cancellation reports it). Reads
/// (`wait`, `snapshot`, `find`, `text`, `expect`…) never do.
pub fn plan_step_has_effects(step: &PlanStep) -> bool {
    !matches!(
        step,
        PlanStep::Wait { .. }
            | PlanStep::Snapshot { .. }
            | PlanStep::Find(_)
            | PlanStep::Text(_)
            | PlanStep::Html(_)
            | PlanStep::Meta(_)
            | PlanStep::Pdf(_)
            | PlanStep::Screenshot { .. }
            | PlanStep::Expect(_)
            | PlanStep::Audit(_)
            | PlanStep::Insights(_)
    ) && !matches!(step, PlanStep::Canopy(query) if !query.requires_lease())
}

/// The `error` object of a failed plan step: code, message and, when present, the
/// (already redacted) `details` such as `EXPECT_FAILED` expected/actual.
pub fn plan_step_error(error: &CommandError) -> serde_json::Value {
    let mut value = serde_json::json!({"code": error.code, "message": error.message});
    if let Some(details) = &error.details {
        value["details"] = details.clone();
    }
    value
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
        WaitCondition::Handoff => WaitCondition::Handoff,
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
        locator: point
            .locator
            .as_ref()
            .map(|locator| Box::new(locator.neutralized())),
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
        locator: point
            .locator
            .as_ref()
            .map(|locator| locator.interpolate(variables).map(Box::new))
            .transpose()?,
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

#[cfg(test)]
mod s032_tests {
    use super::*;
    use serde_json::{Value, json};

    fn step(value: Value) -> Result<PlanStep, CommandError> {
        let step: PlanStep = serde_json::from_value(value)
            .map_err(|error| CommandError::invalid_argument(error.to_string()))?;
        step.validate()?;
        Ok(step)
    }

    #[test]
    fn s032_r1_plan_route_and_emulation_steps_validation() {
        let add = step(json!({"op":"route","action":"add",
            "rule":{"url":"*/api/cart","fulfill":{"status":500,"body":"{}"}}}))
        .unwrap();
        assert_eq!(add.op_name(), "route");
        assert!(plan_step_has_effects(&add));
        match add.to_command("s", Some("L"), 1_000).unwrap() {
            Command::Route(query) => {
                assert_eq!(query.space, "s");
                assert_eq!(query.lease.as_deref(), Some("L"));
                assert_eq!(query.action, "add");
            }
            other => panic!("{other:?}"),
        }
        assert!(step(json!({"op":"route","action":"remove","id":"rt1"})).is_ok());
        assert!(step(json!({"op":"route","action":"clear"})).is_ok());
        for bad in [
            // list is a read: use the route command, not a plan step.
            json!({"op":"route","action":"list"}),
            json!({"op":"route","action":"clear","space":"x"}),
            json!({"op":"route","action":"clear","lease":"L"}),
            json!({"op":"route","action":"add","rule":{"url":"*","fulfill":{"status":99}}}),
            json!({"op":"route","action":"remove"}),
            json!({"op":"emulation","cpuThrottling":99}),
            json!({"op":"emulation","space":"x","touch":true}),
            json!({"op":"emulation","lease":"L","touch":true}),
            json!({"op":"emulation","reset":true,"touch":true}),
            // har and trace stay out of plans.
            json!({"op":"har"}),
            json!({"op":"trace","action":"start"}),
        ] {
            assert!(step(bad.clone()).is_err(), "{bad}");
        }
        let emulation =
            step(json!({"op":"emulation","network":"slow3g","cpuThrottling":4,"as":"env"}))
                .unwrap();
        assert_eq!(emulation.op_name(), "emulation");
        assert_eq!(emulation.as_var(), Some("env"));
        assert!(plan_step_has_effects(&emulation));
        match emulation.to_command("s", Some("L"), 1_000).unwrap() {
            Command::Emulation {
                space,
                lease,
                cpu_throttling,
                network,
                ..
            } => {
                assert_eq!(space, "s");
                assert_eq!(lease.as_deref(), Some("L"));
                assert_eq!(cpu_throttling, Some(4.0));
                assert!(network.is_some());
            }
            other => panic!("{other:?}"),
        }
        assert!(step(json!({"op":"emulation","reset":true})).is_ok());
    }

    #[test]
    fn s032_r1_plan_route_variables_substitution() {
        let raw = step(json!({"op":"route","action":"add","rule":{
            "url":"${base}/api/*",
            "fulfill":{"status":500,"headers":{"x-run":"${run}"},"body":"`${literal}`"}}}))
        .unwrap();
        let variables = BTreeMap::from([
            ("base".to_string(), "http://127.0.0.1:8080".to_string()),
            ("run".to_string(), "7".to_string()),
        ]);
        let PlanStep::Route(query) = raw.interpolate(&variables).unwrap() else {
            panic!("route step");
        };
        let rule = query.rule.as_ref().unwrap();
        assert_eq!(rule.url.as_deref(), Some("http://127.0.0.1:8080/api/*"));
        let fulfill = rule.fulfill.as_ref().unwrap();
        assert_eq!(fulfill.headers["x-run"], "7");
        // Bodies are never interpolated (`${}` is JavaScript template syntax).
        assert_eq!(fulfill.body.as_deref(), Some("`${literal}`"));
        let next = step(json!({"op":"route","action":"add","rule":{
            "url":"*","continue":{"headers":{"authorization":"Bearer ${token}"}}}}))
        .unwrap();
        let PlanStep::Route(query) = next
            .interpolate(&BTreeMap::from([("token".to_string(), "abc".to_string())]))
            .unwrap()
        else {
            panic!("route step");
        };
        assert_eq!(
            query.rule.unwrap().continue_with.unwrap().headers["authorization"],
            "Bearer abc"
        );
        assert_eq!(
            raw.interpolate(&BTreeMap::new()).unwrap_err().code,
            "PLAN_VARIABLE_MISSING"
        );
    }

    #[test]
    fn s032_r1_evidence_reexecution_includes_route_and_emulation() {
        let mut recorder = EvidenceRecorder::new(
            "e1".into(),
            "s".into(),
            EvidenceConfig::new(false, None, None, None),
            1_000,
            10,
        );
        let add = json!({"space":"s","lease":"L","action":"add",
            "rule":{"url":"*/api","fulfill":{"status":500,"body":"SECRET-BODY"}}});
        let file = json!({"space":"s","action":"add",
            "rule":{"url":"*/logo.png","fulfill":{"bodyFile":"logo.png"}}});
        let list = json!({"space":"s","action":"list"});
        let emulation = json!({"space":"s","lease":"L","network":"slow3g","cpuThrottling":4});
        let planned = json!({"space":"s","steps":[
            {"op":"route","action":"clear"},
            {"op":"emulation","reset":true}
        ]});
        recorder.record_command("route", &add, Ok(()), 1, None, 11, 1_001);
        recorder.record_command("route", &file, Ok(()), 1, None, 12, 1_002);
        recorder.record_command("route", &list, Ok(()), 1, None, 13, 1_003);
        recorder.record_command("emulation", &emulation, Ok(()), 1, None, 14, 1_004);
        recorder.record_command("plan", &planned, Ok(()), 1, None, 15, 1_005);
        let plan = derive_reexecution_plan(recorder.entries());
        let steps = plan["plan"]["steps"].as_array().unwrap();
        let ops: Vec<&str> = steps.iter().map(|s| s["op"].as_str().unwrap()).collect();
        assert_eq!(
            ops,
            ["route", "route", "emulation", "route", "emulation"],
            "{plan}"
        );
        for step in steps {
            assert!(
                serde_json::from_value::<PlanStep>(step.clone()).is_ok(),
                "{step}"
            );
        }
        assert_eq!(steps[1]["rule"]["fulfill"]["bodyFile"], "logo.png");
        assert_eq!(steps[2]["network"], "slow3g");
        let text = plan.to_string();
        assert!(
            !text.contains("SECRET-BODY") && !text.contains("\"L\""),
            "{text}"
        );
        // A redacted inline body is flagged for the user to supply again.
        let notes = plan["annotations"][0]["notes"].to_string();
        assert!(notes.contains("body"), "{plan}");
    }

    /// The engine records every plan step as its own command and then the plan itself
    /// (at its end, with the start time): the derived plan keeps the concrete steps once
    /// and does not expand the plan again (its `${name}` would have no value).
    #[test]
    fn s032_r1_evidence_plan_steps_are_not_duplicated() {
        let mut recorder = EvidenceRecorder::new(
            "e1".into(),
            "s".into(),
            EvidenceConfig::new(false, None, None, None),
            1_000,
            10,
        );
        let add = json!({"space":"s","action":"add",
            "rule":{"url":"http://127.0.0.1:9/api","fulfill":{"status":500}}});
        let emulation = json!({"space":"s","cpuThrottling":2});
        let planned = json!({"space":"s","variables":{"base":"http://127.0.0.1:9"},"steps":[
            {"op":"route","action":"add","rule":{"url":"${base}/api","fulfill":{"status":500}}},
            {"op":"emulation","cpuThrottling":2}
        ]});
        // A command before the plan in the same millisecond is not one of its steps.
        let earlier = json!({"space":"s","url":"http://127.0.0.1:9/"});
        recorder.record_command("navigate", &earlier, Ok(()), 1, None, 10, 1_000);
        recorder.record_command("route", &add, Ok(()), 1, None, 11, 1_001);
        recorder.record_command("emulation", &emulation, Ok(()), 1, None, 12, 1_002);
        recorder.record_command("plan", &planned, Ok(()), 5, None, 13, 1_000);
        // A plan whose steps were not recorded (other ops before it) is still expanded.
        let other = json!({"space":"s","steps":[{"op":"scrollBy","dy":100}]});
        recorder.record_command("plan", &other, Ok(()), 1, None, 14, 1_002);
        let plan = derive_reexecution_plan(recorder.entries());
        let ops: Vec<&str> = plan["plan"]["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["op"].as_str().unwrap())
            .collect();
        assert_eq!(
            ops,
            ["navigate", "route", "emulation", "scrollBy"],
            "{plan}"
        );
        assert!(!plan.to_string().contains("${base}"), "{plan}");
    }
}
