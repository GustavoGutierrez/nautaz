//! What the desktop window uses of the CEF engine (`nautaz_runtime::window`).

use crate::engine::{Engine, InputLane, Surface};
use nautaz_protocol::{
    AppMemory, CanopyTool, Command, CommandError, FaviconState, Frame, LayoutState, SslFacts,
};
use nautaz_runtime::SpaceState;
use nautaz_runtime::cancel::CancelRegistry;
use nautaz_runtime::window::{self, PageSurface, SharedSurface, WindowEngine};
use serde_json::Value;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

impl PageSurface for Surface {
    fn state(&self) -> &SpaceState {
        &self.state
    }
    fn frame(&self) -> &Frame {
        &self.frame
    }
    fn favicon(&self) -> &FaviconState {
        &self.favicon
    }
    fn security(&self) -> Option<&SslFacts> {
        self.security.as_ref()
    }
    fn recording(&self) -> bool {
        self.recording.is_active()
    }
}

impl window::InputLane for InputLane {
    fn space(&self) -> &str {
        self.space()
    }
    fn execute(&self, command: Command) -> Result<Value, CommandError> {
        self.execute(command)
    }
}

impl WindowEngine for Engine {
    fn surfaces(&self) -> Vec<SharedSurface> {
        self.surfaces().into_iter().map(|s| s as _).collect()
    }
    fn app_memory(&self) -> AppMemory {
        self.app_memory().clone()
    }
    fn canopy_active(&self, space: &str) -> Vec<CanopyTool> {
        self.canopy_active(space)
    }
    fn input_lane(&self, space: &str) -> Option<Rc<dyn window::InputLane>> {
        self.input_lane(space).map(|lane| Rc::new(lane) as _)
    }
    fn attach_layout(&mut self) -> Arc<Mutex<LayoutState>> {
        self.attach_layout()
    }
    fn cancel_registry(&self) -> Arc<CancelRegistry> {
        self.cancel_registry()
    }
    fn execute_observe(&mut self, command: Command) -> Result<Value, CommandError> {
        self.execute_observe(command)
    }
    fn execute_user(&mut self, command: Command) -> Result<Value, CommandError> {
        self.execute_user(command)
    }
    fn set_frame_rate(&self, space: &str, fps: i32) -> bool {
        self.set_frame_rate(space, fps)
    }
    fn set_other_spaces(&mut self, count: usize) {
        self.count_other_spaces(count);
    }
}
