//! Layout hooks of the desktop window: the `ui.layout` stdin test hook, the queued UI
//! layout action (focus/overview run through the engine like an agent's `layout`), the
//! texture sync of drawn spaces (spec 010) and the focus/restore icon.

use eframe::egui::{self, Color32, Stroke};
use nautaz_runtime::window::PageSurface;

/// Four corner brackets: pointing out = maximize, pointing in = restore.
pub(crate) fn paint_toggle_icon(
    painter: &egui::Painter,
    center: egui::Pos2,
    restore: bool,
    ink: Color32,
) {
    let stroke = Stroke::new(1.5_f32, ink);
    let outer = 6.0;
    let arm = 3.5;
    for (sx, sy) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        // The corner point and the direction of its two arms.
        let (corner, dir) = if restore {
            (
                center + egui::vec2(sx * (outer - arm), sy * (outer - arm)),
                egui::vec2(sx, sy),
            )
        } else {
            (
                center + egui::vec2(sx * outer, sy * outer),
                egui::vec2(-sx, -sy),
            )
        };
        painter.line_segment([corner, corner + egui::vec2(dir.x * arm, 0.0)], stroke);
        painter.line_segment([corner, corner + egui::vec2(0.0, dir.y * arm)], stroke);
    }
}

/// `layout` command built by the UI (presentation only; the human never fits the viewport).
pub fn layout_command(action: &str, space: Option<String>) -> nautaz_protocol::Command {
    nautaz_protocol::Command::Layout {
        action: action.to_string(),
        space,
        fit_viewport: None,
        lease: None,
    }
}

impl super::Viewer {
    /// Desktop-only stdin hook for tests: `{"id":"1","method":"ui.layout","params":
    /// {"action":"maximize","space":"ID"}}` runs exactly what the tile button, the header
    /// double-click, the strip or Esc run (`source:"user"`). Not part of the protocol.
    pub(super) fn ui_layout_command(
        &mut self,
        line: &[u8],
        start: std::time::Instant,
    ) -> Option<nautaz_protocol::Response> {
        let value: serde_json::Value = serde_json::from_slice(line).ok()?;
        if value.get("method")?.as_str()? != "ui.layout" {
            return None;
        }
        let id = value
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("invalid")
            .to_owned();
        let params = value.get("params").cloned().unwrap_or_default();
        let action = params.get("action").and_then(|v| v.as_str()).unwrap_or("");
        let space = params
            .get("space")
            .and_then(|v| v.as_str())
            .map(str::to_owned);
        let result = self.user_layout(layout_command(action, space));
        Some(nautaz_protocol::respond(id, start, result))
    }

    /// Runs a layout action of the person (`source:"user"`) and records it in the host's
    /// activity log (spec 014: source `ui`), for the space it names or the focused one.
    fn user_layout(
        &mut self,
        command: nautaz_protocol::Command,
    ) -> Result<serde_json::Value, nautaz_protocol::CommandError> {
        let (method, space) = command_target(&command);
        let start = std::time::Instant::now();
        let mut engine = self.engine.borrow_mut();
        let result = engine.inner_mut().execute_user(command);
        if let Some(space) = space.or_else(|| self.view.last_maximized.clone()) {
            let duration_ms = start.elapsed().as_secs_f64() * 1000.0;
            engine.record_external(
                &space,
                &method,
                nautaz_protocol::ActivitySource::Ui,
                &result,
                duration_ms,
            );
        }
        result
    }

    /// Queues the UI layout action for the engine (same path as an agent; spec 016: it runs
    /// as a task in queue order, so a command that waits never freezes the click).
    pub(super) fn run_pending_layout(&mut self) {
        let Some(command) = self.pending_layout.take() else {
            return;
        };
        let fallback = self.view.last_maximized.clone();
        self.submit_ui(crate::commands::UiJob::Layout { command, fallback });
    }

    /// Uploads the latest OSR frame of `surface` when it changed and returns its texture.
    /// Call it only for a space that is drawn this frame (spec 010).
    pub(super) fn sync_texture(
        &mut self,
        ctx: &egui::Context,
        surface: &dyn PageSurface,
    ) -> egui::TextureId {
        let started = std::time::Instant::now();
        let frame = crate::textures::FrameRef {
            width: surface.frame().width,
            height: surface.frame().height,
            generation: surface.frame().generation,
            bgra: &surface.frame().bgra,
        };
        // Spec 016: drawn spaces paint at the window rate.
        self.drawn
            .insert(surface.state().id.clone(), std::time::Instant::now());
        let (texture, uploaded) = self.textures.sync(ctx, &surface.state().id, frame);
        if let Some(bytes) = uploaded {
            self.perf.upload(started.elapsed(), bytes);
        }
        texture
    }
}

/// Wire method and target space of a command (`layout` + `params.space`).
pub(crate) fn command_target(command: &nautaz_protocol::Command) -> (String, Option<String>) {
    let value = serde_json::to_value(command).unwrap_or_default();
    let method = value["method"].as_str().unwrap_or("unknown").to_owned();
    let space = value["params"]["space"].as_str().map(str::to_owned);
    (method, space)
}
