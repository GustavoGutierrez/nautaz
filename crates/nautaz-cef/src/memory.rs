//! Spec 011: CEF side of the memory measurement.
//!
//! - Renderer: [`RendererMarker`] renames the renderer main thread to `nautaz-r<child id>`
//!   once WebKit is initialized. Sandboxed renderers run in their own PID namespace and keep
//!   the zygote command line, so this marker is how the browser maps a Chromium child id to a
//!   real PID (`prctl(PR_SET_NAME)` is allowed by the renderer seccomp policy).
//! - Browser: [`MemoryState`] owns the `/proc` sampler and, for every new sample, maps each
//!   space's frames (`<hex child id>-<token>` identifiers, OOPIFs included) to those renderers.

use cef::{
    Browser, CefString, CefStringList, ImplBrowser, ImplCommandLine, ImplRenderProcessHandler,
    RenderProcessHandler, WrapRenderProcessHandler, command_line_get_global, rc::Rc as _,
    wrap_render_process_handler,
};
use nautaz_protocol::{
    AppMemory, MEMORY_INTERVAL_MS, MEMORY_STALE_AFTER_MS, MemorySample, SpaceMemory,
    SpaceRenderers, attribute_memory, renderer_marker, unix_time_ms,
};
use nautaz_runtime::memory::{MemorySampler, set_current_thread_name};
use serde_json::{Value, json};
use std::collections::BTreeMap;

wrap_render_process_handler! {
    pub(crate) struct RendererMarker;
    impl RenderProcessHandler {
        fn on_web_kit_initialized(&self) {
            mark_renderer();
        }
        // Spec 051 (E01): unhandled rejections of each main-world context. Spec 058 (C4):
        // receipts of the input that reaches it.
        fn on_context_created(
            &self,
            _browser: Option<&mut cef::Browser>,
            _frame: Option<&mut cef::Frame>,
            context: Option<&mut cef::V8Context>,
        ) {
            if let Some(context) = context {
                crate::renderer_errors::watch_rejections(Some(&mut *context));
                crate::input_receipts::context_created(context);
            }
        }
        fn on_context_released(
            &self,
            _browser: Option<&mut cef::Browser>,
            _frame: Option<&mut cef::Frame>,
            context: Option<&mut cef::V8Context>,
        ) {
            crate::input_receipts::context_released(context);
        }
        fn on_process_message_received(
            &self,
            _browser: Option<&mut cef::Browser>,
            frame: Option<&mut cef::Frame>,
            _source: cef::ProcessId,
            message: Option<&mut cef::ProcessMessage>,
        ) -> ::std::os::raw::c_int {
            crate::input_receipts::receive_listen(frame, message)
        }
        // Spec 051 (E01): forward uncaught exceptions with their stack to the browser.
        fn on_uncaught_exception(
            &self,
            _browser: Option<&mut cef::Browser>,
            frame: Option<&mut cef::Frame>,
            _context: Option<&mut cef::V8Context>,
            exception: Option<&mut cef::V8Exception>,
            stack_trace: Option<&mut cef::V8StackTrace>,
        ) {
            crate::renderer_errors::forward_uncaught_exception(frame, exception, stack_trace);
        }
    }
}

/// Renderer process only: publish the Chromium child id as the main-thread name.
// Unused outside Linux while the Windows/macOS engine stays gated (spec 034).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn mark_renderer() {
    let Some(command_line) = command_line_get_global() else {
        return;
    };
    let value = command_line.switch_value(Some(&CefString::from("renderer-client-id")));
    let value = CefString::from(&value).to_string();
    let Some(marker) = value.parse::<u32>().ok().and_then(renderer_marker) else {
        return;
    };
    set_current_thread_name(&marker);
}

/// Frame identifiers of one browser (main frame and every OOPIF).
pub(crate) fn frame_identifiers(browser: &Browser) -> Vec<String> {
    let mut identifiers = CefStringList::new();
    browser.frame_identifiers(Some(&mut identifiers));
    identifiers.into_iter().collect()
}

/// Browser-side sampler handle and the latest app total.
pub(crate) struct MemoryState {
    sampler: MemorySampler,
    generation: u64,
    app: AppMemory,
    /// Sum of navigation ids seen at the last pass; a change asks for an early sample.
    navigation_mark: u64,
}

impl MemoryState {
    pub(crate) fn start() -> Self {
        let sampler = MemorySampler::start(std::process::id());
        let app = if sampler.supported() {
            AppMemory::default()
        } else {
            AppMemory::unsupported()
        };
        Self {
            sampler,
            generation: 0,
            app,
            navigation_mark: 0,
        }
    }

    pub(crate) fn initial_space_memory(&self) -> SpaceMemory {
        if self.sampler.supported() {
            SpaceMemory::default()
        } else {
            SpaceMemory::unsupported()
        }
    }

    pub(crate) fn request_now(&self) {
        self.sampler.request_now();
    }

    pub(crate) fn app(&self) -> &AppMemory {
        &self.app
    }

    /// Event hint: any committed navigation changes which renderers a space uses.
    pub(crate) fn observe_navigations(&mut self, mark: u64) {
        if mark != self.navigation_mark {
            self.navigation_mark = mark;
            self.sampler.request_now();
        }
    }

    /// The latest sample if it was not attributed yet (cheap: one mutex, no `/proc`).
    pub(crate) fn take_new_sample(&mut self) -> Option<std::sync::Arc<MemorySample>> {
        let (generation, sample) = self.sampler.latest()?;
        if generation == self.generation {
            return None;
        }
        self.generation = generation;
        Some(sample)
    }

    /// Attributes `sample` to `spaces` (renderer child ids per space) and keeps the app
    /// total; returns the new memory per space.
    pub(crate) fn attribute(
        &mut self,
        sample: &MemorySample,
        spaces: &[SpaceRenderers],
        previous: &BTreeMap<String, SpaceMemory>,
    ) -> BTreeMap<String, SpaceMemory> {
        let (memory, app) = attribute_memory(spaces, sample, previous);
        self.app = app;
        memory
    }

    /// `capabilities.memory`.
    pub(crate) fn capability(&self) -> Value {
        json!({
            "supported": self.sampler.supported(),
            "source": if self.sampler.supported() { "linux-proc" } else { "none" },
            "metric": "pss",
            "fallbackMetric": "rss",
            "scope": "process",
            "intervalMs": MEMORY_INTERVAL_MS,
            "staleAfterMs": MEMORY_STALE_AFTER_MS,
            "rendererAttribution": "frame-child-id+renderer-thread-marker",
            "appTotal": "process-tree-once",
            "jsHeap": false,
        })
    }

    /// Result of the `memory` command.
    pub(crate) fn report(&self, spaces: Vec<(String, &SpaceMemory)>) -> Value {
        let now = unix_time_ms();
        let spaces: Vec<Value> = spaces
            .into_iter()
            .map(|(space, memory)| json!({"space": space, "memory": memory.view(now)}))
            .collect();
        json!({
            "app": self.app.view(now),
            "spaces": spaces,
            "intervalMs": MEMORY_INTERVAL_MS,
            "staleAfterMs": MEMORY_STALE_AFTER_MS,
        })
    }
}
