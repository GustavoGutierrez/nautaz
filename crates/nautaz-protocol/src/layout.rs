//! Desktop mosaic layout: maximize one space or show the grid (`layout` command).
//!
//! Pure model only; the engine applies viewport changes and the desktop UI draws the mode.
//!
//! Policy:
//! - Maximize is presentation only by default: the page viewport, timers, paints,
//!   recording and probes of every space are untouched, including the hidden ones.
//! - `fitViewport:true` is opt-in. It resizes the maximized space to the workspace area
//!   and is lease-gated because it changes the page layout. Restore (or switching or
//!   closing) puts the previous viewport back only when nobody changed it meanwhile.
//! - Without the desktop UI (`--service`, `serve`, headless) the command is a harmless
//!   no-op: `{applied:false, reason:"NO_DESKTOP"}`, never an error.
//! - The last action wins, whether it came from the human UI or from an agent.

use super::*;

use serde::Serialize;
use serde_json::{Value, json};

pub const LAYOUT_NO_DESKTOP: &str = "NO_DESKTOP";
pub const LAYOUT_NO_AREA: &str = "NO_LAYOUT_AREA";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutAction {
    Maximize { fit_viewport: bool },
    Restore,
    Status,
}

/// Validates the wire arguments of `layout`. `space` is required by `maximize` and
/// rejected elsewhere; `fitViewport` is only meaningful with `maximize`.
pub fn parse_layout_request(
    action: &str,
    space: Option<&str>,
    fit_viewport: Option<bool>,
) -> Result<LayoutAction, CommandError> {
    match action {
        "maximize" => {
            if space.is_none_or(|space| space.trim().is_empty()) {
                return Err(CommandError::invalid_argument(
                    "layout maximize requires space",
                ));
            }
            Ok(LayoutAction::Maximize {
                fit_viewport: fit_viewport.unwrap_or(false),
            })
        }
        "restore" | "status" => {
            if space.is_some() {
                return Err(CommandError::invalid_argument(format!(
                    "space is only valid with layout maximize, not {action}"
                )));
            }
            if fit_viewport.is_some() {
                return Err(CommandError::invalid_argument(format!(
                    "fitViewport is only valid with layout maximize, not {action}"
                )));
            }
            Ok(if action == "restore" {
                LayoutAction::Restore
            } else {
                LayoutAction::Status
            })
        }
        other => Err(CommandError::invalid_argument(format!(
            "layout action must be maximize, restore or status; got {other:?}"
        ))),
    }
}

/// Only the viewport-mutating form needs the space lease.
pub fn layout_requires_lease(action: &str, fit_viewport: Option<bool>) -> bool {
    action == "maximize" && fit_viewport == Some(true)
}

/// Who issued the last layout change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LayoutSource {
    User,
    Agent,
}

/// Viewport saved by `fitViewport` so restore can put it back.
#[derive(Debug, Clone, PartialEq)]
pub struct FitRecord {
    pub previous: Viewport,
    pub applied: Viewport,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum LayoutMode {
    #[default]
    Grid,
    Maximized {
        space: String,
        fit: Option<FitRecord>,
    },
}

/// A viewport the engine must apply (`fit` on maximize, `restore` on undo).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ViewportChange {
    pub space: String,
    pub viewport: Viewport,
    pub reason: &'static str,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LayoutOutcome {
    pub changed: bool,
    pub viewport_changes: Vec<ViewportChange>,
}

/// Largest valid viewport that fits the maximized area (logical points).
pub fn fit_viewport_for_area(width: u32, height: u32) -> Viewport {
    Viewport {
        width: width.clamp(240, 3840),
        height: height.clamp(200, 2160),
    }
}

#[derive(Debug, Clone, Default)]
pub struct LayoutState {
    mode: LayoutMode,
    area: Option<(u32, u32)>,
    source: Option<LayoutSource>,
    changes: u64,
}

impl LayoutState {
    pub fn mode(&self) -> &LayoutMode {
        &self.mode
    }

    pub fn maximized(&self) -> Option<&str> {
        match &self.mode {
            LayoutMode::Maximized { space, .. } => Some(space),
            LayoutMode::Grid => None,
        }
    }

    pub fn fit_active(&self) -> bool {
        matches!(&self.mode, LayoutMode::Maximized { fit: Some(_), .. })
    }

    /// The desktop reports the image area a maximized space would get (logical points).
    pub fn set_area(&mut self, width: f32, height: f32) {
        if width.is_finite() && height.is_finite() && width >= 1.0 && height >= 1.0 {
            self.area = Some((width.floor() as u32, height.floor() as u32));
        }
    }

    pub fn area(&self) -> Option<(u32, u32)> {
        self.area
    }

    /// Maximize `space`. `current` reads a live space's viewport (`None` = unknown space).
    pub fn maximize(
        &mut self,
        space: &str,
        fit_viewport: bool,
        source: LayoutSource,
        current: impl Fn(&str) -> Option<Viewport>,
    ) -> Result<LayoutOutcome, CommandError> {
        let target_viewport = current(space).ok_or("Unknown space")?;
        let target_fit = if fit_viewport {
            let (width, height) = self.area.ok_or_else(|| {
                CommandError::new(
                    LAYOUT_NO_AREA,
                    "The desktop has not reported the workspace area yet; retry after the first frame",
                )
            })?;
            Some(fit_viewport_for_area(width, height))
        } else {
            None
        };
        let mut outcome = LayoutOutcome::default();
        let mut previous = target_viewport.clone();
        if let LayoutMode::Maximized {
            space: old,
            fit: Some(record),
        } = &self.mode
        {
            let untouched = current(old).as_ref() == Some(&record.applied);
            if old == space && target_fit.is_some() {
                // Re-fit the same space: keep the viewport saved before the first fit,
                // unless someone changed it meanwhile (then that one is the new baseline).
                if untouched {
                    previous = record.previous.clone();
                }
            } else if untouched {
                outcome.viewport_changes.push(ViewportChange {
                    space: old.clone(),
                    viewport: record.previous.clone(),
                    reason: "restore",
                });
            }
        }
        let fit = target_fit.map(|applied| {
            if target_viewport != applied {
                outcome.viewport_changes.push(ViewportChange {
                    space: space.to_string(),
                    viewport: applied.clone(),
                    reason: "fit",
                });
            }
            FitRecord { previous, applied }
        });
        let mode = LayoutMode::Maximized {
            space: space.to_string(),
            fit,
        };
        outcome.changed = mode != self.mode || !outcome.viewport_changes.is_empty();
        self.mode = mode;
        self.record(source, outcome.changed);
        Ok(outcome)
    }

    /// Back to the grid; a fitted viewport is restored only if it was not changed since.
    pub fn restore(
        &mut self,
        source: LayoutSource,
        current: impl Fn(&str) -> Option<Viewport>,
    ) -> LayoutOutcome {
        let mut outcome = LayoutOutcome::default();
        if let LayoutMode::Maximized { space, fit } = &self.mode {
            outcome.changed = true;
            if let Some(record) = fit
                && current(space).as_ref() == Some(&record.applied)
            {
                outcome.viewport_changes.push(ViewportChange {
                    space: space.clone(),
                    viewport: record.previous.clone(),
                    reason: "restore",
                });
            }
        }
        self.mode = LayoutMode::Grid;
        self.record(source, outcome.changed);
        outcome
    }

    /// A closed space cannot stay maximized: back to the grid. Returns whether it changed.
    pub fn space_closed(&mut self, space: &str) -> bool {
        if self.maximized() == Some(space) {
            self.mode = LayoutMode::Grid;
            self.changes += 1;
            true
        } else {
            false
        }
    }

    fn record(&mut self, source: LayoutSource, changed: bool) {
        self.source = Some(source);
        if changed {
            self.changes += 1;
        }
    }

    /// `{mode, space?, fitViewport, source, changes}` (+ saved viewports when fitted).
    pub fn status(&self) -> Value {
        let mut value = json!({
            "desktop": true,
            "mode": if self.maximized().is_some() { "maximized" } else { "grid" },
            "fitViewport": self.fit_active(),
            "source": self.source,
            "changes": self.changes,
        });
        if let LayoutMode::Maximized { space, fit } = &self.mode {
            value["space"] = json!(space);
            if let Some(record) = fit {
                value["previousViewport"] = json!(record.previous);
                value["fittedViewport"] = json!(record.applied);
            }
        }
        if let Some((width, height)) = self.area {
            value["area"] = json!({"width": width, "height": height});
        }
        value
    }

    /// Per-space view for `status`: the global mode plus whether this space is maximized.
    pub fn status_for(&self, space: &str) -> Value {
        let mut value = self.status();
        value["maximized"] = json!(self.maximized() == Some(space));
        value
    }
}

/// Result of an applied `maximize`/`restore`.
pub fn layout_result(state: &LayoutState, outcome: &LayoutOutcome) -> Value {
    let mut value = state.status();
    value["applied"] = json!(true);
    value["changed"] = json!(outcome.changed);
    value["viewportChanges"] = json!(outcome.viewport_changes);
    value
}

/// Result of any `layout` action without the desktop UI: explicit, never an error.
pub fn layout_no_desktop(action: &LayoutAction) -> Value {
    let mut value = json!({
        "desktop": false,
        "mode": "grid",
        "fitViewport": false,
    });
    value["reason"] = json!(LAYOUT_NO_DESKTOP);
    if !matches!(action, LayoutAction::Status) {
        value["applied"] = json!(false);
    }
    value
}

/// `capabilities.layout`.
pub fn layout_capabilities(desktop: bool) -> Value {
    json!({
        "desktop": desktop,
        "actions": ["maximize", "restore", "status"],
        "modes": ["grid", "maximized"],
        "defaultPolicy": "presentation",
        "fitViewport": {"optIn": true, "leaseGated": true, "restoresPreviousViewport": true},
        "backgroundSpaces": "running",
        "hiddenSpacesThrottled": false,
        "noDesktop": {"applied": false, "reason": LAYOUT_NO_DESKTOP},
        "humanControls": ["panelFocusButton", "headerDoubleClick", "escape", "spaceList", "toolbar"],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn vp(width: u32, height: u32) -> Viewport {
        Viewport { width, height }
    }

    struct Spaces(BTreeMap<String, Viewport>);
    impl Spaces {
        fn new(ids: &[&str]) -> Self {
            Self(
                ids.iter()
                    .map(|id| (id.to_string(), vp(1280, 800)))
                    .collect(),
            )
        }
        fn get(&self) -> impl Fn(&str) -> Option<Viewport> + '_ {
            |id| self.0.get(id).cloned()
        }
        fn apply(&mut self, outcome: &LayoutOutcome) {
            for change in &outcome.viewport_changes {
                self.0.insert(change.space.clone(), change.viewport.clone());
            }
        }
    }

    #[test]
    fn parse_validates_actions_and_arguments() {
        assert_eq!(
            parse_layout_request("maximize", Some("a"), None).unwrap(),
            LayoutAction::Maximize {
                fit_viewport: false
            }
        );
        assert_eq!(
            parse_layout_request("maximize", Some("a"), Some(true)).unwrap(),
            LayoutAction::Maximize { fit_viewport: true }
        );
        assert_eq!(
            parse_layout_request("restore", None, None).unwrap(),
            LayoutAction::Restore
        );
        assert_eq!(
            parse_layout_request("status", None, None).unwrap(),
            LayoutAction::Status
        );
        for (action, space, fit) in [
            ("maximize", None, None),
            ("maximize", Some(" "), None),
            ("restore", Some("a"), None),
            ("restore", None, Some(false)),
            ("status", None, Some(true)),
            ("status", Some("a"), None),
            ("minimize", Some("a"), None),
            ("", None, None),
        ] {
            assert_eq!(
                parse_layout_request(action, space, fit).unwrap_err().code,
                "INVALID_ARGUMENT",
                "{action} {space:?} {fit:?}"
            );
        }
    }

    #[test]
    fn wire_command_validates_and_gates_only_fit_viewport() {
        let parse = |json: &str| -> Request { serde_json::from_str(json).unwrap() };
        let presentation =
            parse(r#"{"id":"1","method":"layout","params":{"action":"maximize","space":"a"}}"#);
        presentation.command.validate().unwrap();
        assert!(!presentation.command.requires_lease());
        let fit = parse(
            r#"{"id":"1","method":"layout","params":{"action":"maximize","space":"a","fitViewport":true,"lease":"tok"}}"#,
        );
        fit.command.validate().unwrap();
        assert!(fit.command.requires_lease());
        assert_eq!(fit.command.lease_token(), Some("tok"));
        for json in [
            r#"{"id":"1","method":"layout","params":{"action":"restore"}}"#,
            r#"{"id":"1","method":"layout","params":{"action":"status"}}"#,
            r#"{"id":"1","method":"layout","params":{"action":"maximize","space":"a","fitViewport":false}}"#,
        ] {
            let request = parse(json);
            request.command.validate().unwrap();
            assert!(!request.command.requires_lease(), "{json}");
        }
        for json in [
            r#"{"id":"1","method":"layout","params":{"action":"maximize"}}"#,
            r#"{"id":"1","method":"layout","params":{"action":"restore","space":"a"}}"#,
            r#"{"id":"1","method":"layout","params":{"action":"zoom"}}"#,
        ] {
            assert_eq!(
                parse(json).command.validate().unwrap_err().code,
                "INVALID_ARGUMENT",
                "{json}"
            );
        }
        assert!(
            serde_json::from_str::<Request>(
                r#"{"id":"1","method":"layout","params":{"action":"status","bogus":1}}"#
            )
            .is_err()
        );
        assert!(!layout_requires_lease("restore", None));
        assert!(layout_requires_lease("maximize", Some(true)));
    }

    #[test]
    fn grid_maximize_switch_and_restore() {
        let spaces = Spaces::new(&["a", "b", "c"]);
        let mut layout = LayoutState::default();
        assert_eq!(layout.mode(), &LayoutMode::Grid);
        assert_eq!(layout.status()["mode"], "grid");

        let outcome = layout
            .maximize("a", false, LayoutSource::Agent, spaces.get())
            .unwrap();
        assert!(outcome.changed);
        assert!(outcome.viewport_changes.is_empty());
        assert_eq!(layout.maximized(), Some("a"));
        let status = layout.status();
        assert_eq!(status["mode"], "maximized");
        assert_eq!(status["space"], "a");
        assert_eq!(status["fitViewport"], false);
        assert_eq!(status["source"], "agent");
        assert_eq!(layout.status_for("a")["maximized"], true);
        assert_eq!(layout.status_for("b")["maximized"], false);

        // Same request again is idempotent.
        let again = layout
            .maximize("a", false, LayoutSource::Agent, spaces.get())
            .unwrap();
        assert!(!again.changed);

        // Switching keeps maximized mode; the user wins over the agent (last wins).
        let switched = layout
            .maximize("b", false, LayoutSource::User, spaces.get())
            .unwrap();
        assert!(switched.changed);
        assert_eq!(layout.maximized(), Some("b"));
        assert_eq!(layout.status()["source"], "user");

        let restored = layout.restore(LayoutSource::Agent, spaces.get());
        assert!(restored.changed);
        assert!(restored.viewport_changes.is_empty());
        assert_eq!(layout.mode(), &LayoutMode::Grid);
        assert_eq!(layout.status()["source"], "agent");
        assert!(layout.status().get("space").is_none());

        // Restore in grid is a harmless no-op.
        assert!(!layout.restore(LayoutSource::User, spaces.get()).changed);
    }

    #[test]
    fn unknown_space_is_rejected_without_changing_mode() {
        let spaces = Spaces::new(&["a"]);
        let mut layout = LayoutState::default();
        layout
            .maximize("a", false, LayoutSource::User, spaces.get())
            .unwrap();
        assert!(
            layout
                .maximize("zzz", false, LayoutSource::Agent, spaces.get())
                .is_err()
        );
        assert_eq!(layout.maximized(), Some("a"));
    }

    #[test]
    fn closing_the_maximized_space_returns_to_grid() {
        let spaces = Spaces::new(&["a", "b"]);
        let mut layout = LayoutState::default();
        layout
            .maximize("a", false, LayoutSource::Agent, spaces.get())
            .unwrap();
        assert!(!layout.space_closed("b"));
        assert_eq!(layout.maximized(), Some("a"));
        assert!(layout.space_closed("a"));
        assert_eq!(layout.mode(), &LayoutMode::Grid);
        assert!(!layout.space_closed("a"));
    }

    #[test]
    fn fit_viewport_requires_a_reported_area() {
        let spaces = Spaces::new(&["a"]);
        let mut layout = LayoutState::default();
        let error = layout
            .maximize("a", true, LayoutSource::Agent, spaces.get())
            .unwrap_err();
        assert_eq!(error.code, LAYOUT_NO_AREA);
        assert_eq!(layout.mode(), &LayoutMode::Grid);
        layout.set_area(f32::NAN, 10.0);
        layout.set_area(0.0, 10.0);
        assert_eq!(layout.area(), None);
        layout.set_area(1600.7, 700.2);
        assert_eq!(layout.area(), Some((1600, 700)));
    }

    #[test]
    fn fit_area_is_clamped_to_valid_viewports() {
        assert_eq!(fit_viewport_for_area(1600, 700), vp(1600, 700));
        assert_eq!(fit_viewport_for_area(100, 50), vp(240, 200));
        assert_eq!(fit_viewport_for_area(9000, 9000), vp(3840, 2160));
        fit_viewport_for_area(0, 0).validate().unwrap();
    }

    #[test]
    fn fit_viewport_saves_and_restores_the_previous_viewport() {
        let mut spaces = Spaces::new(&["a", "b"]);
        let mut layout = LayoutState::default();
        layout.set_area(1600.0, 700.0);

        let fit = layout
            .maximize("a", true, LayoutSource::Agent, spaces.get())
            .unwrap();
        assert_eq!(
            fit.viewport_changes,
            vec![ViewportChange {
                space: "a".into(),
                viewport: vp(1600, 700),
                reason: "fit"
            }]
        );
        spaces.apply(&fit);
        let status = layout.status();
        assert_eq!(status["fitViewport"], true);
        assert_eq!(
            status["previousViewport"],
            json!({"width":1280,"height":800})
        );
        assert_eq!(status["fittedViewport"], json!({"width":1600,"height":700}));

        let restored = layout.restore(LayoutSource::User, spaces.get());
        assert_eq!(
            restored.viewport_changes,
            vec![ViewportChange {
                space: "a".into(),
                viewport: vp(1280, 800),
                reason: "restore"
            }]
        );
        spaces.apply(&restored);
        assert_eq!(spaces.0["a"], vp(1280, 800));
        assert!(!layout.fit_active());
    }

    #[test]
    fn restore_keeps_a_viewport_changed_after_the_fit() {
        let mut spaces = Spaces::new(&["a"]);
        let mut layout = LayoutState::default();
        layout.set_area(1600.0, 700.0);
        let fit = layout
            .maximize("a", true, LayoutSource::Agent, spaces.get())
            .unwrap();
        spaces.apply(&fit);
        // Someone sends `viewport` explicitly while maximized: that choice wins.
        spaces.0.insert("a".into(), vp(800, 600));
        let restored = layout.restore(LayoutSource::Agent, spaces.get());
        assert!(restored.changed);
        assert!(restored.viewport_changes.is_empty());
    }

    #[test]
    fn switching_from_a_fitted_space_restores_it_first() {
        let mut spaces = Spaces::new(&["a", "b"]);
        let mut layout = LayoutState::default();
        layout.set_area(1600.0, 700.0);
        let fit = layout
            .maximize("a", true, LayoutSource::Agent, spaces.get())
            .unwrap();
        spaces.apply(&fit);

        // Presentation-only switch to b: a goes back to its viewport, b is untouched.
        let switched = layout
            .maximize("b", false, LayoutSource::User, spaces.get())
            .unwrap();
        assert_eq!(
            switched.viewport_changes,
            vec![ViewportChange {
                space: "a".into(),
                viewport: vp(1280, 800),
                reason: "restore"
            }]
        );
        spaces.apply(&switched);
        assert!(!layout.fit_active());
        assert_eq!(spaces.0["b"], vp(1280, 800));

        // Fitted switch b -> a: a fitted again, b untouched.
        let fit_b = layout
            .maximize("b", true, LayoutSource::Agent, spaces.get())
            .unwrap();
        spaces.apply(&fit_b);
        let fit_a = layout
            .maximize("a", true, LayoutSource::Agent, spaces.get())
            .unwrap();
        assert_eq!(fit_a.viewport_changes.len(), 2);
        assert_eq!(fit_a.viewport_changes[0].space, "b");
        assert_eq!(fit_a.viewport_changes[0].viewport, vp(1280, 800));
        assert_eq!(fit_a.viewport_changes[1].space, "a");
        assert_eq!(fit_a.viewport_changes[1].viewport, vp(1600, 700));
        spaces.apply(&fit_a);
        assert_eq!(spaces.0["b"], vp(1280, 800));
    }

    #[test]
    fn same_space_presentation_maximize_undoes_its_fit() {
        let mut spaces = Spaces::new(&["a"]);
        let mut layout = LayoutState::default();
        layout.set_area(1600.0, 700.0);
        let fit = layout
            .maximize("a", true, LayoutSource::Agent, spaces.get())
            .unwrap();
        spaces.apply(&fit);
        let plain = layout
            .maximize("a", false, LayoutSource::User, spaces.get())
            .unwrap();
        assert_eq!(plain.viewport_changes[0].viewport, vp(1280, 800));
        spaces.apply(&plain);
        assert_eq!(layout.maximized(), Some("a"));
        assert!(!layout.fit_active());
    }

    #[test]
    fn refit_keeps_the_original_viewport() {
        let mut spaces = Spaces::new(&["a"]);
        let mut layout = LayoutState::default();
        layout.set_area(1600.0, 700.0);
        let fit = layout
            .maximize("a", true, LayoutSource::Agent, spaces.get())
            .unwrap();
        spaces.apply(&fit);
        // Same request: nothing to do.
        let same = layout
            .maximize("a", true, LayoutSource::Agent, spaces.get())
            .unwrap();
        assert!(!same.changed);
        // The window grew: re-fit, but restore still goes back to 1280x800.
        layout.set_area(1800.0, 900.0);
        let refit = layout
            .maximize("a", true, LayoutSource::Agent, spaces.get())
            .unwrap();
        assert_eq!(refit.viewport_changes.len(), 1);
        assert_eq!(refit.viewport_changes[0].viewport, vp(1800, 900));
        spaces.apply(&refit);
        let restored = layout.restore(LayoutSource::Agent, spaces.get());
        assert_eq!(restored.viewport_changes[0].viewport, vp(1280, 800));
    }

    #[test]
    fn closing_a_fitted_maximized_space_drops_the_record() {
        let mut spaces = Spaces::new(&["a"]);
        let mut layout = LayoutState::default();
        layout.set_area(1600.0, 700.0);
        let fit = layout
            .maximize("a", true, LayoutSource::Agent, spaces.get())
            .unwrap();
        spaces.apply(&fit);
        assert!(layout.space_closed("a"));
        spaces.0.remove("a");
        let restored = layout.restore(LayoutSource::Agent, spaces.get());
        assert!(!restored.changed);
        assert!(restored.viewport_changes.is_empty());
    }

    #[test]
    fn no_desktop_results_are_explicit_no_ops() {
        for action in [
            LayoutAction::Maximize { fit_viewport: true },
            LayoutAction::Restore,
        ] {
            let value = layout_no_desktop(&action);
            assert_eq!(value["applied"], false);
            assert_eq!(value["reason"], LAYOUT_NO_DESKTOP);
            assert_eq!(value["mode"], "grid");
            assert_eq!(value["desktop"], false);
        }
        let status = layout_no_desktop(&LayoutAction::Status);
        assert_eq!(status["mode"], "grid");
        assert_eq!(status["fitViewport"], false);
        assert_eq!(status["desktop"], false);
        assert!(status.get("applied").is_none());
        assert_eq!(layout_capabilities(false)["desktop"], false);
        assert_eq!(layout_capabilities(true)["fitViewport"]["leaseGated"], true);
    }

    #[test]
    fn plan_layout_step_targets_the_plan_space_only_for_maximize() {
        let step: PlanStep =
            serde_json::from_str(r#"{"op":"layout","action":"maximize","fitViewport":true}"#)
                .unwrap();
        step.validate().unwrap();
        assert_eq!(step.op_name(), "layout");
        match step.to_command("s1", Some("tok"), 1000).unwrap() {
            Command::Layout {
                action,
                space,
                fit_viewport,
                lease,
            } => {
                assert_eq!(action, "maximize");
                assert_eq!(space.as_deref(), Some("s1"));
                assert_eq!(fit_viewport, Some(true));
                assert_eq!(lease.as_deref(), Some("tok"));
            }
            other => panic!("{other:?}"),
        }
        let restore: PlanStep =
            serde_json::from_str(r#"{"op":"layout","action":"restore","as":"l"}"#).unwrap();
        restore.validate().unwrap();
        assert_eq!(restore.as_var(), Some("l"));
        assert!(matches!(
            restore.to_command("s1", None, 1000).unwrap(),
            Command::Layout { space: None, .. }
        ));
        let bad: PlanStep =
            serde_json::from_str(r#"{"op":"layout","action":"restore","fitViewport":true}"#)
                .unwrap();
        assert_eq!(bad.validate().unwrap_err().code, "INVALID_ARGUMENT");
    }

    #[test]
    fn layout_result_reports_changes() {
        let spaces = Spaces::new(&["a"]);
        let mut layout = LayoutState::default();
        let outcome = layout
            .maximize("a", false, LayoutSource::Agent, spaces.get())
            .unwrap();
        let value = layout_result(&layout, &outcome);
        assert_eq!(value["applied"], true);
        assert_eq!(value["changed"], true);
        assert_eq!(value["mode"], "maximized");
        assert_eq!(value["viewportChanges"], json!([]));
    }
}
