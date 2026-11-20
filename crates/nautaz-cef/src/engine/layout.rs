//! `layout` command: desktop mosaic maximize/restore (pure model in `nautaz_protocol::layout`).
//!
//! Maximize never pauses anything: no `was_hidden`, no frame-rate change. Hidden OSR spaces
//! stay "visible" to CEF, keep painting through `on_paint` and keep their timers, network,
//! JS, recording, waits and plans. Only `fitViewport:true` touches a page (its viewport).

use super::Engine;
use cef::{ImplBrowser, ImplBrowserHost};
use nautaz_protocol::{
    Command, CommandError, LayoutAction, LayoutSource, LayoutState, Viewport, layout_capabilities,
    layout_no_desktop, layout_result, parse_layout_request, unix_time_ms,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

impl Engine {
    /// Called once by the desktop UI: from now on `layout` applies instead of `NO_DESKTOP`.
    pub fn attach_layout(&mut self) -> Arc<Mutex<LayoutState>> {
        self.layout
            .get_or_insert_with(|| Arc::new(Mutex::new(LayoutState::default())))
            .clone()
    }

    /// Runs a command on behalf of the human UI (layout `source:"user"`); same path,
    /// validation and evidence as an agent command.
    pub fn execute_user(&mut self, command: Command) -> Result<Value, CommandError> {
        self.layout_source = LayoutSource::User;
        let result = self.execute(command);
        self.layout_source = LayoutSource::Agent;
        result
    }

    pub(super) fn execute_layout(&mut self, command: Command) -> Result<Value, CommandError> {
        let Command::Layout {
            action,
            space,
            fit_viewport,
            lease,
        } = command
        else {
            unreachable!("layout dispatch")
        };
        let parsed = parse_layout_request(&action, space.as_deref(), fit_viewport)?;
        let Some(layout) = self.layout.clone() else {
            return Ok(layout_no_desktop(&parsed));
        };
        let source = self.layout_source;
        let current = |id: &str| -> Option<Viewport> {
            self.pages
                .get(id)
                .map(|page| page.shared.lock().unwrap().state.viewport.clone())
        };
        let mut state = layout.lock().unwrap();
        let outcome = match parsed {
            LayoutAction::Status => return Ok(state.status()),
            LayoutAction::Maximize { fit_viewport } => {
                let space = space.expect("validated");
                if fit_viewport {
                    // Resizing changes page layout: gated by the space lease like `viewport`.
                    let page = self.pages.get(&space).ok_or("Unknown space")?;
                    page.shared
                        .lock()
                        .unwrap()
                        .state
                        .check_lease(lease.as_deref(), unix_time_ms())?;
                }
                state.maximize(&space, fit_viewport, source, current)?
            }
            LayoutAction::Restore => state.restore(source, current),
        };
        for change in &outcome.viewport_changes {
            let Some(page) = self.pages.get(&change.space) else {
                continue;
            };
            page.shared.lock().unwrap().state.viewport = change.viewport.clone();
            if let Some(host) = page.browser.host() {
                host.was_resized();
            }
        }
        let mut result = layout_result(&state, &outcome);
        result["by"] = json!(source);
        Ok(result)
    }

    /// A closed space cannot stay maximized.
    pub(super) fn layout_space_closed(&mut self, space: &str) {
        if let Some(layout) = &self.layout {
            layout.lock().unwrap().space_closed(space);
        }
    }

    /// Evidence target of a `layout` without `space` (restore/status): the maximized space.
    pub(super) fn layout_evidence_space(&self, command: &Command) -> Option<String> {
        match command {
            Command::Layout { space: None, .. } => self
                .layout
                .as_ref()
                .and_then(|layout| layout.lock().unwrap().maximized().map(str::to_string)),
            _ => None,
        }
    }

    /// Adds `capabilities.layout` (+ the command name) and `status.layout`.
    pub(super) fn layout_decorate(&self, command: &LayoutDecoration, value: &mut Value) {
        match command {
            LayoutDecoration::Capabilities => {
                value["layout"] = layout_capabilities(self.layout.is_some());
                if let Some(commands) = value["commands"].as_array_mut()
                    && !commands.iter().any(|c| c == "layout")
                {
                    commands.push(json!("layout"));
                }
            }
            LayoutDecoration::Status(space) => {
                value["layout"] = match &self.layout {
                    Some(layout) => layout.lock().unwrap().status_for(space),
                    None => layout_no_desktop(&LayoutAction::Status),
                };
            }
            LayoutDecoration::None => {}
        }
    }
}

/// Which read-only results get layout facts.
pub(super) enum LayoutDecoration {
    Capabilities,
    Status(String),
    None,
}
impl LayoutDecoration {
    pub(super) fn of(command: &Command) -> Self {
        match command {
            Command::Capabilities => Self::Capabilities,
            Command::Status { space } => Self::Status(space.clone()),
            _ => Self::None,
        }
    }
}
