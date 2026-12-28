//! Spec 054: the agent activity glow in the window.
//!
//! A wgpu paint callback per drawn page panel, painted right after the page texture (and
//! under the agent cursor), clipped to the visible page rect: mosaic tile, mixed layout,
//! focused panel or the 1:1 scroll view. It is never drawn into the CEF OSR buffer, so
//! `screenshot`, `record`, evidence frames and `expect` visual cannot contain it; it adds
//! no widget (the pointer and the keyboard never see it) and no repaint of its own (the
//! window already redraws at ≥ 60 Hz to pump CEF, spec 010).
//!
//! Decisions (who controls a space, fades, the halo's curves, the uniform values) live in
//! the pure `agent_glow_model`; this file only gathers the facts and talks to the GPU.
//! With the glow disabled, or both components off, a frame does nothing but a cheap check
//! of the preferences file once a second.

use crate::Viewer;
use crate::agent_glow_model::{
    self as model, ActorFact, Fade, GlowConfig, GlowFrame, Motion, SpaceSignal, UNIFORM_FLOATS,
};
use eframe::egui;
use eframe::egui_wgpu::{self, wgpu};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// Panels drawn at once (the engine allows 8 spaces; groups and popups stay below this).
const MAX_SLOTS: u64 = 16;
/// How often the window re-reads `desktop.json` for edits made outside the window.
const FILE_CHECK: Duration = Duration::from_secs(1);
/// How often the system's reduced-motion setting is re-read while a glow is shown.
const MOTION_CHECK: Duration = Duration::from_secs(10);

/// GPU objects, kept in egui-wgpu's callback resources.
struct GlowGpu {
    pipeline: wgpu::RenderPipeline,
    buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    stride: u64,
}

/// Builds the pipeline once; `Err` (shader or pipeline rejected) leaves the glow off with
/// the reason in `ui.glow` instead of a crash.
pub(crate) fn install(state: &egui_wgpu::RenderState) -> Result<bool, String> {
    let device = &state.device;
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("nautaz-agent-glow"),
        source: wgpu::ShaderSource::Wgsl(include_str!("agent_glow.wgsl").into()),
    });
    let block = (UNIFORM_FLOATS * 4) as u64;
    let align = u64::from(device.limits().min_uniform_buffer_offset_alignment.max(1));
    let stride = block.div_ceil(align) * align;
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("nautaz-agent-glow"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: wgpu::BufferSize::new(block),
            },
            count: None,
        }],
    });
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("nautaz-agent-glow"),
        size: stride * MAX_SLOTS,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("nautaz-agent-glow"),
        layout: &layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &buffer,
                offset: 0,
                size: wgpu::BufferSize::new(block),
            }),
        }],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("nautaz-agent-glow"),
        bind_group_layouts: &[&layout],
        push_constant_ranges: &[],
    });
    // Same blending as egui's own pipeline (premultiplied alpha).
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("nautaz-agent-glow"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: state.target_format,
                blend: Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::OneMinusDstAlpha,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        multiview: None,
        cache: None,
    });
    if let Some(error) = ready(device.pop_error_scope()).flatten() {
        return Err(error.to_string());
    }
    state.renderer.write().callback_resources.insert(GlowGpu {
        pipeline,
        buffer,
        bind_group,
        stride,
    });
    Ok(state.target_format.is_srgb())
}

/// Polls a future that native wgpu resolves at once (error scopes); `None` if pending.
fn ready<F: std::future::Future>(future: F) -> Option<F::Output> {
    let mut future = std::pin::pin!(future);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    match future.as_mut().poll(&mut context) {
        std::task::Poll::Ready(value) => Some(value),
        std::task::Poll::Pending => None,
    }
}

/// One panel's draw: its slot in the uniform buffer and the values for that slot.
struct GlowCallback {
    slot: u64,
    data: [f32; UNIFORM_FLOATS],
}

impl egui_wgpu::CallbackTrait for GlowCallback {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &egui_wgpu::ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(gpu) = resources.get::<GlowGpu>() {
            let bytes: Vec<u8> = self.data.iter().flat_map(|v| v.to_ne_bytes()).collect();
            queue.write_buffer(&gpu.buffer, self.slot * gpu.stride, &bytes);
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &egui_wgpu::CallbackResources,
    ) {
        if let Some(gpu) = resources.get::<GlowGpu>() {
            pass.set_pipeline(&gpu.pipeline);
            pass.set_bind_group(0, &gpu.bind_group, &[(self.slot * gpu.stride) as u32]);
            pass.draw(0..3, 0..1);
        }
    }
}

/// Renderer state.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Gpu {
    Ready { linear: bool },
    Unavailable(String),
}

/// What one drawn panel showed last frame (the `ui.glow` / `ui.view` report).
#[derive(Debug, Clone)]
pub(crate) struct PanelGlow {
    pub controlled: bool,
    pub level: f32,
    pub rect: Option<egui::Rect>,
    /// Last luma measured under the page (adaptive contrast) and whether it counts as light.
    pub luma: Option<f32>,
    pub light: bool,
}

/// Page brightness under one glowing space (adaptive contrast of the dots).
#[derive(Debug, Clone, Copy)]
struct PageTone {
    luma: Option<f32>,
    light: bool,
    measured: Instant,
}

pub(crate) struct GlowUi {
    pub gpu: Gpu,
    fades: HashMap<String, Fade>,
    controlled: HashMap<String, bool>,
    last_tick: Option<Instant>,
    epoch: Instant,
    frame: Option<(GlowFrame, Motion)>,
    next_slot: u64,
    drawn: HashMap<String, egui::Rect>,
    /// Page brightness per glowing space, re-measured every `LUMA_EVERY_MS` while it glows.
    tones: HashMap<String, PageTone>,
    /// System reduced-motion setting, refreshed off the UI thread.
    reduced_os: Arc<AtomicBool>,
    reduced_checking: Arc<AtomicBool>,
    reduced_checked: Option<Instant>,
    /// `ui.glow {reducedMotion}` test override.
    pub reduced_override: Option<bool>,
    /// `ui.glow {force}` test override per space.
    pub forced: HashMap<String, bool>,
    file_checked: Instant,
    /// Text of the Settings color fields while they are edited.
    pub hex: [String; 6],
    /// Warnings of the last parse (file or `ui.glow`).
    pub warnings: Vec<String>,
    /// Spec 054 perf: CPU time spent on the glow this frame and panels drawn.
    pub cpu: Duration,
    /// Frames that drew at least one glow, since start (reported).
    pub frames_drawn: u64,
}

impl GlowUi {
    pub fn new(gpu: Gpu, reduced: bool) -> Self {
        GlowUi {
            gpu,
            fades: HashMap::new(),
            controlled: HashMap::new(),
            last_tick: None,
            epoch: Instant::now(),
            frame: None,
            next_slot: 0,
            drawn: HashMap::new(),
            tones: HashMap::new(),
            reduced_os: Arc::new(AtomicBool::new(reduced)),
            reduced_checking: Arc::new(AtomicBool::new(false)),
            reduced_checked: Some(Instant::now()),
            reduced_override: None,
            forced: HashMap::new(),
            file_checked: Instant::now(),
            hex: Default::default(),
            warnings: Vec::new(),
            cpu: Duration::ZERO,
            frames_drawn: 0,
        }
    }

    pub fn reduced_motion(&self) -> bool {
        self.reduced_override
            .unwrap_or_else(|| self.reduced_os.load(Ordering::Relaxed))
    }

    /// Re-reads the system setting in a thread (gsettings can take a few ms).
    fn refresh_reduced_motion(&mut self) {
        if self
            .reduced_checked
            .is_some_and(|at| at.elapsed() < MOTION_CHECK)
            || self.reduced_checking.swap(true, Ordering::Relaxed)
        {
            return;
        }
        self.reduced_checked = Some(Instant::now());
        let (flag, busy) = (self.reduced_os.clone(), self.reduced_checking.clone());
        let spawned = std::thread::Builder::new()
            .name("nautaz-motion".into())
            .spawn(move || {
                flag.store(crate::reduced_motion(), Ordering::Relaxed);
                busy.store(false, Ordering::Relaxed);
            });
        if spawned.is_err() {
            self.reduced_checking.store(false, Ordering::Relaxed);
        }
    }

    /// Report of the drawn panels.
    pub fn panel(&self, space: &str) -> PanelGlow {
        PanelGlow {
            controlled: self.controlled.get(space).copied().unwrap_or(false),
            level: self.fades.get(space).map_or(0.0, Fade::level),
            rect: self.drawn.get(space).copied(),
            luma: self.tones.get(space).and_then(|t| t.luma),
            light: self.tones.get(space).is_some_and(|t| t.light),
        }
    }

    /// Panels that drew a glow this frame.
    pub fn panel_count_drawn(&self) -> usize {
        self.drawn.len()
    }

    pub fn motion(&self) -> Option<Motion> {
        self.frame.map(|(_, m)| m)
    }
}

impl Viewer {
    /// Start of a frame: re-reads the preferences file when it changed, decides which
    /// spaces an agent controls and advances their fades. `ids` = spaces that exist.
    pub(crate) fn glow_begin(&mut self, ids: &[String]) {
        let started = Instant::now();
        self.glow.next_slot = 0;
        self.glow.drawn.clear();
        self.glow.frame = None;
        if self.glow.file_checked.elapsed() >= FILE_CHECK {
            self.glow.file_checked = Instant::now();
            if let Some(warnings) = self.prefs.reload_agent_glow() {
                for warning in &warnings {
                    eprintln!(
                        "nautaz desktop: warning: {CONFIG}: {warning}",
                        CONFIG = model::CONFIG_KEY
                    );
                }
                self.glow.warnings = warnings;
            }
        }
        let config = self.prefs.settings().agent_glow;
        let now = Instant::now();
        let dt = self
            .glow
            .last_tick
            .map_or(0.0, |at| (now - at).as_secs_f32() * 1000.0);
        self.glow.last_tick = Some(now);
        if !model::draws_anything(&config) || matches!(self.glow.gpu, Gpu::Unavailable(_)) {
            self.glow.fades.clear();
            self.glow.controlled.clear();
            self.glow.tones.clear();
            self.glow.cpu = started.elapsed();
            return;
        }
        let now_ms = nautaz_protocol::unix_time_ms();
        let registry = self.engine_view.connections.clone();
        let registry = registry.as_ref().and_then(|r| r.lock().ok());
        self.glow.controlled.clear();
        for id in ids {
            let mut signal = SpaceSignal {
                manual: self.supervision.control.as_deref() == Some(id.as_str()),
                handoff_taken: self.handoff_taken(id),
                ..Default::default()
            };
            if let Some(registry) = registry.as_ref() {
                if let Some(actor) = registry.actor(id) {
                    signal.actor = Some(ActorFact {
                        agent: model::is_agent_label(&actor.provenance.client),
                        at_ms: actor.at_ms,
                    });
                    signal.stopped = actor
                        .provenance
                        .connection
                        .as_deref()
                        .and_then(|c| registry.state(c))
                        .is_some_and(|s| s != nautaz_protocol::ConnectionState::Active);
                }
                signal.in_flight = registry.connections().iter().any(|c| {
                    c.state == nautaz_protocol::ConnectionState::Active
                        && c.in_flight
                            .iter()
                            .any(|f| f.space.as_deref() == Some(id.as_str()))
                });
            }
            let on = self
                .glow
                .forced
                .get(id)
                .copied()
                .unwrap_or_else(|| model::agent_in_control(&signal, now_ms));
            self.glow.controlled.insert(id.clone(), on);
            if on || self.glow.fades.contains_key(id) {
                let fade = self.glow.fades.entry(id.clone()).or_default();
                fade.step(
                    on,
                    dt.min(250.0),
                    config.animation.fade_in_ms,
                    config.animation.fade_out_ms,
                );
            }
        }
        drop(registry);
        self.glow
            .fades
            .retain(|id, fade| !fade.idle() && ids.contains(id));
        self.glow.forced.retain(|id, _| ids.contains(id));
        let fades = &self.glow.fades;
        self.glow.tones.retain(|id, _| fades.contains_key(id));
        if config.dot_matrix.adaptive_contrast {
            self.measure_page_tones(config.dot_matrix.light_threshold);
        }
        if !self.glow.fades.is_empty() {
            self.glow.refresh_reduced_motion();
            let motion = model::motion(&config, self.glow.reduced_motion());
            let t = self.glow.epoch.elapsed().as_secs_f64() * 1000.0;
            self.glow.frame = Some((model::glow_frame(&config, t, motion), motion));
        }
        self.glow.cpu = started.elapsed();
    }

    /// Re-measures the page brightness of each glowing space whose last measure is older
    /// than `LUMA_EVERY_MS`: a sparse sample of its OSR frame (what the panel shows), so
    /// it costs nothing while no space glows.
    fn measure_page_tones(&mut self, threshold: f32) {
        let every = Duration::from_millis(model::LUMA_EVERY_MS);
        let due: Vec<String> = self
            .glow
            .fades
            .keys()
            .filter(|id| {
                self.glow
                    .tones
                    .get(*id)
                    .is_none_or(|t| t.measured.elapsed() >= every)
            })
            .cloned()
            .collect();
        for id in due {
            let luma = self.engine_view.surfaces.iter().find_map(|shared| {
                let surface = shared.lock().ok()?;
                (surface.state().id == id).then(|| {
                    let frame = surface.frame();
                    model::page_luma(frame.width, frame.height, &frame.bgra)
                })?
            });
            let was_light = self.glow.tones.get(&id).is_some_and(|t| t.light);
            let light = luma.map_or(was_light, |l| model::page_is_light(l, threshold, was_light));
            self.glow.tones.insert(
                id,
                PageTone {
                    luma,
                    light,
                    measured: Instant::now(),
                },
            );
        }
    }

    /// Paints the glow of `space` over `page` (the visible page rect, already clipped to
    /// the panel). Nothing happens while the space has no fade.
    pub(crate) fn paint_glow(&mut self, ui: &egui::Ui, page: egui::Rect, space: &str) {
        let Some((frame, _)) = self.glow.frame else {
            return;
        };
        let Some(level) = self.glow.fades.get(space).map(Fade::level) else {
            return;
        };
        let Gpu::Ready { linear } = self.glow.gpu else {
            return;
        };
        let page = page.intersect(ui.clip_rect());
        if level <= 0.0 || !page.is_positive() || self.glow.next_slot >= MAX_SLOTS {
            return;
        }
        let started = Instant::now();
        let ppp = ui.ctx().pixels_per_point();
        let config = self.prefs.settings().agent_glow;
        let rect = [
            page.min.x * ppp,
            page.min.y * ppp,
            page.width() * ppp,
            page.height() * ppp,
        ];
        let light = self.glow.tones.get(space).is_some_and(|t| t.light);
        let data = model::uniform(&config, &frame, level, rect, ppp, linear, light);
        let slot = self.glow.next_slot;
        self.glow.next_slot += 1;
        if slot == 0 {
            self.glow.frames_drawn += 1;
        }
        self.glow.drawn.insert(space.to_owned(), page);
        ui.painter()
            .with_clip_rect(page)
            .add(egui_wgpu::Callback::new_paint_callback(
                page,
                GlowCallback { slot, data },
            ));
        self.glow.cpu += started.elapsed();
    }

    /// The glow part of `ui.glow` and `ui.view`.
    pub(crate) fn glow_report(&self) -> serde_json::Value {
        let rect = |r: egui::Rect| serde_json::json!([r.min.x, r.min.y, r.width(), r.height()]);
        let panels: serde_json::Map<String, serde_json::Value> = self
            .view
            .placed
            .iter()
            .map(|(space, _)| {
                let p = self.glow.panel(space);
                (
                    space.clone(),
                    serde_json::json!({
                        "controlled": p.controlled,
                        "level": (p.level * 1000.0).round() / 1000.0,
                        "drawn": p.rect.is_some(),
                        "rect": p.rect.map(rect),
                        "forced": self.glow.forced.get(space),
                        "pageLuma": p.luma.map(|l| (l * 1000.0).round() / 1000.0),
                        "pageLight": p.light,
                    }),
                )
            })
            .collect();
        let config = self.prefs.settings().agent_glow;
        serde_json::json!({
            "config": config.to_json(),
            "renderer": match &self.glow.gpu {
                Gpu::Ready { .. } => serde_json::json!("wgpu"),
                Gpu::Unavailable(reason) => serde_json::json!({"unavailable": reason}),
            },
            "reducedMotion": self.glow.reduced_motion(),
            "reducedMotionOverride": self.glow.reduced_override,
            "motion": self.glow.motion().map(Motion::as_str),
            "panels": panels,
            "framesDrawn": self.glow.frames_drawn,
            "cpuMs": (self.glow.cpu.as_secs_f64() * 1000.0 * 1000.0).round() / 1000.0,
            "warnings": self.glow.warnings,
            "holdMs": model::AGENT_HOLD_MS,
            "path": self.prefs.path().map(|p| p.display().to_string()),
        })
    }

    /// Desktop-only stdin hook for tests (spec 054): `{"method":"ui.glow","params":{…}}`.
    /// `set` = partial `agent_activity_glow` object (saved like the Settings rows; bad
    /// values fall back with `warnings`), `reset:true` = defaults, `force:{space, on}` =
    /// treat a space as agent-controlled or not (`on:null` = back to the real signal),
    /// `reducedMotion:true|false|null` = override the system setting. Without params it
    /// only reports. Not part of the protocol.
    pub(crate) fn ui_glow_command(
        &mut self,
        line: &[u8],
        start: Instant,
    ) -> Option<nautaz_protocol::Response> {
        let value: serde_json::Value = serde_json::from_slice(line).ok()?;
        if value.get("method")?.as_str()? != "ui.glow" {
            return None;
        }
        let id = value
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("invalid")
            .to_owned();
        let params = value.get("params").cloned().unwrap_or_default();
        let fail =
            |message: String| Some(nautaz_protocol::respond(id.clone(), start, Err(message)));
        let mut warnings = Vec::new();
        if params.get("reset").and_then(|v| v.as_bool()) == Some(true) {
            self.set_agent_glow(GlowConfig::default());
        }
        if let Some(patch) = params.get("set") {
            if !patch.is_object() {
                return fail("set must be an object".into());
            }
            let next = self
                .prefs
                .settings()
                .agent_glow
                .patched(patch, &mut warnings);
            self.set_agent_glow(next);
        }
        if let Some(force) = params.get("force") {
            let Some(space) = force.get("space").and_then(|v| v.as_str()) else {
                return fail("force.space must be a space id".into());
            };
            match force.get("on") {
                Some(serde_json::Value::Bool(on)) => {
                    self.glow.forced.insert(space.to_owned(), *on);
                }
                None | Some(serde_json::Value::Null) => {
                    self.glow.forced.remove(space);
                }
                Some(_) => return fail("force.on must be true, false or null".into()),
            }
        }
        match params.get("reducedMotion") {
            None => {}
            Some(serde_json::Value::Bool(b)) => self.glow.reduced_override = Some(*b),
            Some(serde_json::Value::Null) => self.glow.reduced_override = None,
            Some(_) => return fail("reducedMotion must be true, false or null".into()),
        }
        if !warnings.is_empty() {
            self.glow.warnings = warnings.clone();
        }
        let mut report = self.glow_report();
        report["applyWarnings"] = serde_json::json!(warnings);
        Some(nautaz_protocol::respond(id, start, Ok::<_, String>(report)))
    }

    /// Saves a new glow config (Settings rows and `ui.glow`).
    pub(crate) fn set_agent_glow(&mut self, config: GlowConfig) {
        if let Err(e) = self.prefs.set_agent_glow(config) {
            eprintln!("nautaz desktop: warning: cannot save preferences: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::agent_glow_model::UNIFORM_FLOATS;

    const SHADER: &str = include_str!("agent_glow.wgsl");

    #[test]
    fn s054_shader_parses_validates_and_matches_the_uniform_block() {
        let module = naga::front::wgsl::parse_str(SHADER).expect("WGSL parses");
        let info = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .expect("WGSL validates");
        drop(info);
        let (_, global) = module
            .global_variables
            .iter()
            .find(|(_, g)| g.space == naga::AddressSpace::Uniform)
            .expect("one uniform block");
        let size = module.types[global.ty].inner.size(module.to_ctx());
        assert_eq!(size as usize, UNIFORM_FLOATS * 4);
    }

    #[test]
    fn s054_shader_holds_no_color_of_its_own() {
        // Colors reach the shader only as uniforms from the config (`u.primary`…).
        let code: String = SHADER
            .lines()
            .map(|l| l.split("//").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!code.contains('#'), "no hex colors");
        for line in code
            .lines()
            .filter(|l| l.contains("vec3<f32>(") || l.contains("vec4<f32>("))
        {
            // Only the full-screen triangle and the hash vector are literal vectors.
            assert!(
                line.contains("vec4<f32>(x * 2.0")
                    || line.contains("vec2<f32>(12.9898")
                    || line.contains("vec3<f32>(2.2)")
                    || line.contains("vec4<f32>(rgb, a)"),
                "literal vector in the shader: {line}"
            );
        }
    }
}
