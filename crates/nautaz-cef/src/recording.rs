//! F31 on-demand recording of one space; spec 019 adds MP4, H.264 through the system
//! ffmpeg and the agent's cursor and actions drawn on the video.
//!
//! `on_paint` (CEF UI thread) only applies the fps filter, copies the BGRA frame into a
//! pooled buffer and `try_send`s it into a bounded queue; a full queue drops and counts.
//! Agent input reaches the worker as timestamped [`InputMark`]s through a second bounded
//! queue. A dedicated worker thread per recording keeps the last clean frame, draws the
//! overlay of the instant ([`OverlayTimeline`]: eased cursor, click ripples, drag paths,
//! wheel arrows, touch marks, key/typing caption), converts BGRA->I420 (`yuv`) and hands
//! the picture to its sink:
//!
//! - WebM: statically linked libvpx (`shiguredo_libvpx`) + libwebm (`webm`), VFR;
//! - MP4 + VP9: the same libvpx encoder + `nautaz_protocol::Mp4Writer`, VFR;
//! - MP4 + H.264: the user's `ffmpeg` (argv, never a shell) fed raw I420 at a constant
//!   frame rate on its stdin (the last picture is repeated for slots without a paint).
//!
//! While the overlay animates the worker repeats the last frame at the requested fps so
//! a glide or a ripple is visible even when the page itself does not repaint. Without
//! the `recording` feature every action answers `RECORDING_UNAVAILABLE`.

use crate::engine::Shared;
use nautaz_protocol::{
    ArtifactKind, Command, CommandError, InputMark, MAX_CONCURRENT_RECORDINGS,
    MAX_RECORD_DURATION_MS, MAX_RECORD_FPS, MAX_RECORD_HEIGHT, MAX_RECORD_WIDTH, MIN_RECORD_FPS,
    RECORD_QUEUE_CAPACITY, RecordAction, RecordCodec, RecordFormat, RecordingStatus, StopReason,
    parse_record_request, unix_time_ms,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Effective recordings folder (spec 019: `--recordings-dir` > `NAUTAZ_RECORDINGS_DIR` >
/// saved setting > `<artifacts>/recordings`), absolute.
pub fn recordings_dir() -> PathBuf {
    nautaz_runtime::artifact_dirs::dir(ArtifactKind::Recordings)
}

pub fn available() -> bool {
    cfg!(feature = "recording")
}

fn unavailable() -> CommandError {
    CommandError::new(
        "RECORDING_UNAVAILABLE",
        "recording is not compiled in; build with --features recording",
    )
}

/// `RECORDING_CODEC_UNAVAILABLE` for H.264 without a usable ffmpeg.
fn codec_unavailable(info: &nautaz_runtime::ffmpeg::FfmpegInfo) -> CommandError {
    CommandError::new(
        "RECORDING_CODEC_UNAVAILABLE",
        format!(
            "h264 needs the system ffmpeg with an H.264 encoder: {}",
            info.reason.as_deref().unwrap_or("not available")
        ),
    )
    .with_details(json!({
        "codec": "h264",
        "ffmpeg": info,
        "alternatives": [{"format": "mp4", "codec": "vp9"}, {"format": "webm", "codec": "vp8"}],
    }))
}

/// Adds the `record` command and the `recording` block to `capabilities`.
pub fn with_capabilities(mut capabilities: Value) -> Value {
    if let Some(commands) = capabilities["commands"].as_array_mut() {
        commands.push(json!("record"));
    }
    let ffmpeg = nautaz_runtime::ffmpeg::detect();
    let codecs: Vec<&str> = if available() {
        RecordCodec::ALL
            .iter()
            .filter(|codec| codec.is_native() || ffmpeg.available)
            .map(|codec| codec.as_str())
            .collect()
    } else {
        Vec::new()
    };
    let defaults = nautaz_runtime::artifact_dirs::recording_defaults();
    let containers: serde_json::Map<String, Value> = RecordFormat::ALL
        .iter()
        .map(|format| {
            let codecs: Vec<&str> = format.codecs().iter().map(|codec| codec.as_str()).collect();
            (format.as_str().to_string(), json!(codecs))
        })
        .collect();
    capabilities["recording"] = json!({
        "available": available(),
        "container": "webm",
        "formats": if available() { json!(["webm", "mp4"]) } else { json!([]) },
        "containers": containers,
        "codecs": codecs,
        "defaultFormat": if available() { json!(defaults.format) } else { Value::Null },
        "defaultCodec": if available() { json!(defaults.codec) } else { Value::Null },
        "backend": if available() { json!("libvpx (static) + libwebm / built-in MP4 muxer; h264: system ffmpeg") } else { Value::Null },
        "ffmpeg": ffmpeg,
        "fps": {"min": MIN_RECORD_FPS, "max": MAX_RECORD_FPS, "default": nautaz_protocol::DEFAULT_RECORD_FPS},
        "maxDurationClock": "wall",
        "idle": {
            "modes": ["skip", "keep"],
            "default": "skip",
            "thresholdMs": {"min": nautaz_protocol::MIN_IDLE_THRESHOLD_MS, "max": nautaz_protocol::MAX_IDLE_THRESHOLD_MS, "default": nautaz_protocol::DEFAULT_IDLE_THRESHOLD_MS},
            "holdMs": nautaz_protocol::IDLE_HOLD_MS,
            "minorChangePixels": nautaz_protocol::IDLE_MINOR_CHANGE_PIXELS,
            "activity": ["frame-change", "agent-action", "overlay-animation"],
        },
        "tailMs": {"min": 0, "max": nautaz_protocol::MAX_RECORD_TAIL_MS, "default": nautaz_protocol::DEFAULT_RECORD_TAIL_MS, "onAutostop": false},
        "timeline": "vfr-real-timestamps",
        "h264Timeline": "cfr-repeated-frames",
        "mp4Index": {"vp9": "moov-at-end", "h264": "faststart"},
        "defaultMaxDurationMs": nautaz_protocol::DEFAULT_RECORD_MAX_DURATION_MS,
        "maxDurationMs": MAX_RECORD_DURATION_MS,
        "defaultMaxBytes": nautaz_protocol::DEFAULT_RECORD_MAX_BYTES,
        "maxBytes": nautaz_protocol::MAX_RECORD_BYTES,
        "maxWidth": MAX_RECORD_WIDTH,
        "maxHeight": MAX_RECORD_HEIGHT,
        "maxConcurrent": MAX_CONCURRENT_RECORDINGS,
        "queueFrames": RECORD_QUEUE_CAPACITY,
        "cursor": {"default": true, "glideMs": [nautaz_protocol::GLIDE_MIN_MS, nautaz_protocol::GLIDE_MAX_MS]},
        "actions": {"default": true, "marks": ["click", "doubleClick", "rightClick", "drag", "wheel", "touch", "key", "typing"], "typedText": "masked-when-sensitive"},
        "audio": false,
        "hash": "sha256",
        "dir": recordings_dir().display().to_string(),
    });
    capabilities
}

/// `record {space, action, ...}`; lease-gated like every mutating command.
pub fn execute(
    command: Command,
    surfaces: &BTreeMap<String, Shared>,
) -> Result<Value, CommandError> {
    let request = parse_record_request(
        match &command {
            Command::Record { action, .. } => action,
            _ => return Err(CommandError::invalid_argument("not a record command")),
        },
        command.record_params(),
        nautaz_runtime::artifact_dirs::recording_defaults(),
    )?;
    let Command::Record { space, lease, .. } = command else {
        return Err(CommandError::invalid_argument("not a record command"));
    };
    let shared = surfaces.get(&space).ok_or("Unknown space")?;
    shared
        .lock()
        .unwrap()
        .state
        .check_lease(lease.as_deref(), unix_time_ms())?;
    if !available() {
        return Err(unavailable());
    }
    match request {
        RecordAction::Start(config) => {
            if let Some(error) = shared.lock().unwrap().state.renderer_crashed() {
                return Err(error);
            }
            if config.codec == RecordCodec::H264 {
                let info = nautaz_runtime::ffmpeg::detect();
                if !info.available {
                    return Err(codec_unavailable(&info));
                }
            }
            let active = surfaces
                .values()
                .filter(|surface| surface.lock().unwrap().recording.is_active())
                .count();
            if active >= MAX_CONCURRENT_RECORDINGS {
                return Err(CommandError::new(
                    "RECORDING_LIMIT",
                    format!("at most {MAX_CONCURRENT_RECORDINGS} simultaneous recordings"),
                ));
            }
            start(shared, config)
        }
        RecordAction::Stop { tail_ms } => stop(shared, StopReason::Requested, tail_ms),
        RecordAction::Status => {
            refresh(shared);
            let surface = shared.lock().unwrap();
            Ok(json!({"recording": surface.state.recording}))
        }
    }
}

/// Mirror the live recording into `status.recording` (called from `Engine::tick`).
pub fn refresh(shared: &Shared) {
    let mut surface = shared.lock().unwrap();
    if let Some(view) = surface.recording.poll() {
        surface.state.recording = Some(view);
    }
}

/// Stop and finalize before a space closes or the engine shuts down. No-op when idle.
pub fn stop_for_close(shared: &Shared, reason: StopReason) {
    let active = shared.lock().unwrap().recording.is_active();
    if active {
        let _ = stop(shared, reason, None);
    }
}

#[cfg(not(feature = "recording"))]
mod backend {
    use super::*;
    use nautaz_protocol::RecordingConfig;

    /// Feature off: never records, never links a codec.
    #[derive(Default)]
    pub struct SpaceRecorder;
    impl SpaceRecorder {
        #[inline]
        pub fn on_paint(&mut self, _bgra: &[u8], _width: u32, _height: u32) {}
        pub fn is_active(&self) -> bool {
            false
        }
        pub fn poll(&mut self) -> Option<RecordingStatus> {
            None
        }
        pub fn glide_to(&mut self, _x: i32, _y: i32) -> Option<std::time::Duration> {
            None
        }
        pub fn note(&mut self, _mark: InputMark) {}
        pub fn caption_locale(&self) -> Option<nautaz_protocol::CaptionLocale> {
            None
        }
    }
    pub fn start(_shared: &Shared, _config: RecordingConfig) -> Result<Value, CommandError> {
        Err(unavailable())
    }
    pub fn stop(
        _shared: &Shared,
        _reason: StopReason,
        _tail_ms: Option<u64>,
    ) -> Result<Value, CommandError> {
        Err(unavailable())
    }
}

#[cfg(feature = "recording")]
mod backend {
    use super::*;
    use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};
    use nautaz_protocol::{
        CaptionLocale, CursorPalette, FrameChange, FramePacer, FrameSender,
        IDLE_MINOR_CHANGE_PIXELS, IdleCompactor, Mp4Writer, MuxTimeline, Offer, OverlayPalette,
        OverlayTimeline, PaceDecision, RECORD_CONTAINER_RESERVE_BYTES, RECORD_STOP_TIMEOUT_MS,
        RecordingConfig, RecordingCounters, Rgb, Vp9Params, blend_pixel, caption_locale,
        caption_rect, draw_overlay_shapes, fill_rounded_rect, frame_change, frame_queue,
        glide_duration_ms, mp4_index_estimate, overlay_agent_cursor, quota_allows,
        record_dimensions, record_stop_wait_ms,
    };
    use sha2::{Digest, Sha256};
    use shiguredo_libvpx as vpx;
    use std::io::{BufWriter, Read, Write};
    use std::path::Path;
    use std::process::{Child, ChildStdin, Stdio};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::mpsc::{
        Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError, sync_channel,
    };
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    use yuv::{
        YuvChromaSubsampling, YuvConversionMode, YuvPlanarImageMut, YuvRange, YuvStandardMatrix,
    };

    /// Marks queued for the worker; a full queue drops the mark (counted).
    const MARK_QUEUE_CAPACITY: usize = 256;
    const CAPTION_FONT: &[u8] =
        include_bytes!("../../../docs/manual-marca/assets/Manrope-SemiBold.ttf");

    struct CapturedFrame {
        ts_ns: u64,
        bgra: Vec<u8>,
    }

    /// Shared between the producer and the worker.
    #[derive(Default)]
    struct Control {
        reason: Mutex<Option<StopReason>>,
        finished: AtomicBool,
        marks_dropped: AtomicU64,
        /// Spec 019: set by `record stop` while the tail is being recorded.
        tailing: AtomicBool,
        /// Spec 019: the tail the worker keeps visible at the end, in ns.
        tail_ns: AtomicU64,
    }
    impl Control {
        fn request(&self, reason: StopReason) {
            let mut current = self.reason.lock().unwrap();
            if current.is_none() {
                *current = Some(reason);
            }
        }
        fn reason(&self) -> Option<StopReason> {
            *self.reason.lock().unwrap()
        }
    }

    struct Outcome {
        reason: StopReason,
        /// Wall-clock time from start to the end of the recording.
        wall_ms: u64,
        duration_ms: u64,
        file_bytes: Option<u64>,
        path: Option<String>,
        sha256: Option<String>,
        error: Option<String>,
    }

    struct Active {
        id: String,
        config: RecordingConfig,
        encoder: Option<String>,
        width: u32,
        height: u32,
        started: Instant,
        started_at: u64,
        pacer: FramePacer,
        sender: Option<FrameSender<CapturedFrame>>,
        marks: SyncSender<(u64, InputMark)>,
        /// Last cursor target sent to the worker (glides start there).
        target: Option<(i32, i32)>,
        locale: CaptionLocale,
        counters: Arc<RecordingCounters>,
        control: Arc<Control>,
        recycle: Receiver<Vec<u8>>,
        done: Receiver<Outcome>,
    }

    #[derive(Default)]
    pub struct SpaceRecorder {
        active: Option<Active>,
    }

    impl Active {
        fn view(&self, state: &str, outcome: Option<&Outcome>) -> RecordingStatus {
            let mut counts = self.counters.snapshot();
            if let Some(bytes) = outcome.and_then(|o| o.file_bytes) {
                counts.bytes = bytes;
            }
            RecordingStatus {
                id: self.id.clone(),
                state: state.to_string(),
                format: self.config.format,
                codec: self.config.codec,
                encoder: self.encoder.clone(),
                fps: self.config.fps,
                width: self.width,
                height: self.height,
                cursor: self.config.cursor,
                actions: self.config.actions,
                max_duration_ms: self.config.max_duration_ms,
                max_bytes: self.config.max_bytes,
                idle: self.config.idle,
                idle_threshold_ms: self.config.idle_threshold_ms,
                tail_ms: self.config.tail_ms,
                started_at: self.started_at,
                elapsed_ms: outcome
                    .map(|o| o.wall_ms)
                    .unwrap_or_else(|| self.started.elapsed().as_millis() as u64),
                duration_ms: outcome.map_or(0, |o| o.duration_ms),
                counts,
                stop_reason: outcome.map(|o| o.reason).or_else(|| self.control.reason()),
                path: outcome.and_then(|o| o.path.clone()),
                sha256: outcome.and_then(|o| o.sha256.clone()),
                error: outcome.and_then(|o| o.error.clone()),
            }
        }

        fn copy_frame(&self, bgra: &[u8], width: u32, height: u32) -> Vec<u8> {
            let size = (self.width * self.height * 4) as usize;
            let mut buffer = self.recycle.try_recv().unwrap_or_default();
            if width == self.width && height == self.height {
                buffer.clear();
                buffer.extend_from_slice(&bgra[..size]);
                return buffer;
            }
            // Viewport changed after start: crop or pad (black) to the fixed size.
            buffer.clear();
            buffer.resize(size, 0);
            let row = (self.width.min(width) * 4) as usize;
            for y in 0..self.height.min(height) as usize {
                let src = y * width as usize * 4;
                let dst = y * self.width as usize * 4;
                buffer[dst..dst + row].copy_from_slice(&bgra[src..src + row]);
            }
            buffer
        }

        fn elapsed_ms(&self) -> u64 {
            self.started.elapsed().as_millis() as u64
        }

        fn send_mark(&mut self, mark: InputMark) {
            match &mark {
                InputMark::Move { x, y, .. }
                | InputMark::Click { x, y, .. }
                | InputMark::Wheel { x, y, .. } => self.target = Some((*x, *y)),
                InputMark::Drag { to, .. } => self.target = Some(*to),
                InputMark::Touch { .. } | InputMark::Caption { .. } => {}
            }
            if let Err(TrySendError::Full(_)) = self.marks.try_send((self.elapsed_ms(), mark)) {
                self.control.marks_dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    impl SpaceRecorder {
        pub fn is_active(&self) -> bool {
            self.active.is_some()
        }

        fn live(&mut self) -> Option<&mut Active> {
            self.active
                .as_mut()
                .filter(|active| !active.control.finished.load(Ordering::Relaxed))
        }

        /// Spec 019: before a pointer action, start the cursor glide to `(x, y)` and say
        /// how long the action should wait so the video shows the movement. `None` when
        /// not recording, the cursor is off or the jump is too short.
        pub fn glide_to(&mut self, x: i32, y: i32) -> Option<Duration> {
            let active = self.live()?;
            if !active.config.cursor {
                return None;
            }
            let from = active
                .target
                .unwrap_or((active.width as i32 / 2, active.height as i32 / 2));
            let glide_ms = glide_duration_ms(from, (x, y));
            active.send_mark(InputMark::Move { x, y, glide_ms });
            (glide_ms > 0).then(|| Duration::from_millis(glide_ms))
        }

        /// Spec 019: one agent input, shown on the video (cursor and/or action marks).
        pub fn note(&mut self, mark: InputMark) {
            if let Some(active) = self.live()
                && active.config.overlay()
            {
                active.send_mark(mark);
            }
        }

        /// Language of the captions of the active recording.
        pub fn caption_locale(&self) -> Option<CaptionLocale> {
            self.active
                .as_ref()
                .filter(|active| active.config.actions)
                .map(|active| active.locale)
        }

        /// CEF UI thread: fps filter, one copy, non-blocking enqueue. Never encodes.
        pub fn on_paint(&mut self, bgra: &[u8], width: u32, height: u32) {
            let Some(active) = self.active.as_mut() else {
                return;
            };
            if active.sender.is_none() || active.control.finished.load(Ordering::Relaxed) {
                return;
            }
            let elapsed = active.started.elapsed().as_nanos() as u64;
            match active.pacer.admit(elapsed) {
                PaceDecision::Capture { ts_ns } => {
                    let frame = CapturedFrame {
                        ts_ns,
                        bgra: active.copy_frame(bgra, width, height),
                    };
                    if let Some(sender) = &active.sender
                        && sender.offer(frame) == Offer::Closed
                    {
                        active.sender = None;
                    }
                }
                PaceDecision::SkipFps => {
                    active
                        .counters
                        .skipped_by_fps
                        .fetch_add(1, Ordering::Relaxed);
                }
                PaceDecision::Expired => {
                    active.control.request(StopReason::MaxDuration);
                    active.sender = None;
                }
            }
        }

        /// Live view; once the worker reported its outcome the recording becomes the
        /// last stopped one and the recorder is idle again.
        pub fn poll(&mut self) -> Option<RecordingStatus> {
            let active = self.active.as_ref()?;
            match active.done.try_recv() {
                Ok(outcome) => {
                    let view = active.view("stopped", Some(&outcome));
                    self.active = None;
                    Some(view)
                }
                Err(TryRecvError::Disconnected) => {
                    let mut view = active.view("stopped", None);
                    view.stop_reason = Some(StopReason::Error);
                    view.error = Some("recording worker exited without a result".into());
                    self.active = None;
                    Some(view)
                }
                Err(TryRecvError::Empty) => {
                    let state = if active.control.finished.load(Ordering::Relaxed)
                        || active.control.tailing.load(Ordering::Relaxed)
                        || active.sender.is_none()
                    {
                        "stopping"
                    } else {
                        "recording"
                    };
                    Some(active.view(state, None))
                }
            }
        }
    }

    pub fn start(shared: &Shared, config: RecordingConfig) -> Result<Value, CommandError> {
        let mut surface = shared.lock().unwrap();
        if surface.recording.is_active() {
            return Err(CommandError::new(
                "RECORDING_ACTIVE",
                "this space is already recording; stop it first",
            ));
        }
        surface
            .frame
            .require_generation(None)
            .map_err(|message| CommandError::new("NO_FRAME", message))?;
        let (width, height) = record_dimensions(surface.frame.width, surface.frame.height)?;
        let dir = recordings_dir();
        nautaz_runtime::retention::create_private_dir(&dir).map_err(|error| {
            CommandError::new(
                "RECORDING_IO",
                format!("cannot create {}: {error}", dir.display()),
            )
        })?;
        let id = uuid::Uuid::new_v4().to_string();
        let extension = config.format.extension();
        let final_path = dir.join(format!("{id}.{extension}"));
        let part_path = dir.join(format!("{id}.{extension}.part"));
        let file = create_private_file(&part_path).map_err(|error| {
            CommandError::new(
                "RECORDING_IO",
                format!("cannot create {}: {error}", part_path.display()),
            )
        })?;
        let encoder = (config.codec == RecordCodec::H264)
            .then(|| nautaz_runtime::ffmpeg::detect().encoder.clone())
            .flatten();

        let counters = Arc::new(RecordingCounters::default());
        let control = Arc::new(Control::default());
        let (sender, frames) = frame_queue(RECORD_QUEUE_CAPACITY, counters.clone());
        let (marks_tx, marks) = sync_channel(MARK_QUEUE_CAPACITY);
        let (recycle_tx, recycle) = sync_channel(RECORD_QUEUE_CAPACITY + 1);
        let (done_tx, done) = sync_channel(1);
        let (ready_tx, ready) = sync_channel(1);
        let started = Instant::now();
        let locale = caption_locale(
            std::env::var("LC_ALL").ok().as_deref(),
            std::env::var("LC_MESSAGES").ok().as_deref(),
            std::env::var("LANG").ok().as_deref(),
        );
        let job = Job {
            config,
            encoder: encoder.clone(),
            width,
            height,
            started,
            frames,
            marks,
            recycle: recycle_tx,
            counters: counters.clone(),
            control: control.clone(),
            file,
            part_path: part_path.clone(),
            final_path,
            space: surface.state.id.clone(),
            recording_id: id.clone(),
            locale,
        };
        std::thread::Builder::new()
            .name(format!("nautaz-record-{}", &id[..8]))
            .spawn(move || {
                let outcome = run_worker(job, ready_tx);
                let _ = done_tx.send(outcome);
            })
            .map_err(|error| CommandError::new("RECORDING_IO", error.to_string()))?;
        match ready.recv_timeout(Duration::from_millis(RECORD_STOP_TIMEOUT_MS * 2)) {
            Ok(Ok(())) => {}
            Ok(Err(message)) => {
                let _ = std::fs::remove_file(&part_path);
                return Err(CommandError::new("RECORDING_ENCODER", message));
            }
            Err(_) => {
                return Err(CommandError::new(
                    "RECORDING_ENCODER",
                    "encoder did not initialize in time",
                ));
            }
        }
        let mut active = Active {
            id,
            config,
            encoder,
            width,
            height,
            started,
            started_at: unix_time_ms(),
            pacer: FramePacer::new(config.fps, config.max_duration_ms),
            sender: Some(sender),
            marks: marks_tx,
            target: None,
            locale,
            counters,
            control,
            recycle,
            done,
        };
        // The cursor starts where the agent last pointed, if it ever did.
        if config.cursor
            && let Some((x, y)) = surface.state.pointer
        {
            active.send_mark(InputMark::Move { x, y, glide_ms: 0 });
        }
        // Frame 0 is the latest painted frame, so a static page still yields a video.
        let (frame_width, frame_height) = (surface.frame.width, surface.frame.height);
        if let PaceDecision::Capture { ts_ns } = active.pacer.admit(0) {
            let bgra = active.copy_frame(&surface.frame.bgra, frame_width, frame_height);
            if let Some(sender) = &active.sender {
                sender.offer(CapturedFrame { ts_ns, bgra });
            }
        }
        let view = active.view("recording", None);
        surface.recording.active = Some(active);
        surface.state.recording = Some(view.clone());
        Ok(json!({"recording": view}))
    }

    fn not_recording(surface: &crate::engine::Surface) -> Result<Value, CommandError> {
        match surface.state.recording.clone() {
            // Already autostopped (duration/quota): return that result once more.
            Some(view) if view.state == "stopped" => Ok(json!({"recording": view})),
            _ => Err(CommandError::new(
                "NO_RECORDING",
                "this space is not recording",
            )),
        }
    }

    /// Spec 019: `record stop` keeps recording `tailMs` (pumping CEF so the page keeps
    /// painting), then finalizes and returns the path and sha256. Closing a space or
    /// shutting down never waits for a tail.
    pub fn stop(
        shared: &Shared,
        reason: StopReason,
        tail_ms: Option<u64>,
    ) -> Result<Value, CommandError> {
        let requested = reason == StopReason::Requested;
        let tail = {
            let mut surface = shared.lock().unwrap();
            let Some(active) = surface.recording.active.as_mut() else {
                return not_recording(&surface);
            };
            let live = active.sender.is_some() && !active.control.finished.load(Ordering::Relaxed);
            let tail_ms = if requested && live {
                tail_ms.unwrap_or(active.config.tail_ms)
            } else {
                0
            };
            active
                .control
                .tail_ns
                .store(tail_ms * 1_000_000, Ordering::Relaxed);
            active.control.tailing.store(tail_ms > 0, Ordering::Relaxed);
            let control = active.control.clone();
            (Duration::from_millis(tail_ms), control)
        };
        let (tail, control) = tail;
        let tail_started = Instant::now();
        while tail_started.elapsed() < tail && !control.finished.load(Ordering::Relaxed) {
            crate::pump::wait_pump();
            crate::pump::pause(
                (tail.saturating_sub(tail_started.elapsed())).min(Duration::from_millis(10)),
            );
        }
        let (done, bytes) = {
            let mut surface = shared.lock().unwrap();
            let Some(active) = surface.recording.active.as_mut() else {
                return not_recording(&surface);
            };
            active.control.request(reason);
            // Dropping the sender lets the worker drain the queue and finalize.
            active.sender = None;
            let bytes = active.counters.bytes.load(Ordering::Relaxed);
            (
                std::mem::replace(&mut active.done, sync_channel(1).1),
                bytes,
            )
        };
        // Wait outside the surface lock; the worker never touches the surface. Long
        // recordings take longer to finalize (index, sha256): the wait scales with the
        // file and, for a requested stop, keeps CEF pumped meanwhile (closing or shutting
        // down keeps the old 2 s blocking bound).
        let wait = Duration::from_millis(if requested {
            record_stop_wait_ms(bytes)
        } else {
            RECORD_STOP_TIMEOUT_MS
        });
        let outcome = if requested {
            let started = Instant::now();
            loop {
                match done.recv_timeout(Duration::from_millis(10)) {
                    Err(RecvTimeoutError::Timeout) if started.elapsed() < wait => {
                        crate::pump::wait_pump();
                    }
                    other => break other,
                }
            }
        } else {
            done.recv_timeout(wait)
        };
        let mut surface = shared.lock().unwrap();
        let view = match outcome {
            Ok(outcome) => {
                let active = surface
                    .recording
                    .active
                    .take()
                    .ok_or("recording vanished")?;
                active.view("stopped", Some(&outcome))
            }
            Err(RecvTimeoutError::Timeout) => {
                // Keep polling later through the restored receiver.
                let active = surface
                    .recording
                    .active
                    .as_mut()
                    .ok_or("recording vanished")?;
                active.done = done;
                let mut view = active.view("stopping", None);
                view.error = Some(format!(
                    "finalization still running after {} ms",
                    wait.as_millis()
                ));
                view
            }
            Err(RecvTimeoutError::Disconnected) => {
                let active = surface
                    .recording
                    .active
                    .take()
                    .ok_or("recording vanished")?;
                let mut view = active.view("stopped", None);
                view.stop_reason = Some(StopReason::Error);
                view.error = Some("recording worker exited without a result".into());
                view
            }
        };
        surface.state.recording = Some(view.clone());
        Ok(json!({"recording": view}))
    }

    struct Job {
        config: RecordingConfig,
        encoder: Option<String>,
        width: u32,
        height: u32,
        started: Instant,
        frames: Receiver<CapturedFrame>,
        marks: Receiver<(u64, InputMark)>,
        recycle: SyncSender<Vec<u8>>,
        counters: Arc<RecordingCounters>,
        control: Arc<Control>,
        file: std::fs::File,
        part_path: PathBuf,
        final_path: PathBuf,
        space: String,
        recording_id: String,
        locale: CaptionLocale,
    }

    fn encoder_config(config: &RecordingConfig, width: u32, height: u32) -> vpx::EncoderConfig {
        let codec = match config.codec {
            RecordCodec::Vp8 => vpx::CodecConfig::Vp8(vpx::Vp8Config::default()),
            _ => vpx::CodecConfig::Vp9(vpx::Vp9Config {
                row_mt: true,
                tile_columns: Some(2),
                tune_content: Some(vpx::ContentType::Screen),
                ..Default::default()
            }),
        };
        let mut cfg = vpx::EncoderConfig::new(
            width as usize,
            height as usize,
            vpx::ImageFormat::I420,
            codec,
        );
        cfg.fps_numerator = config.fps as usize;
        cfg.fps_denominator = 1;
        cfg.target_bitrate = target_bitrate(width, height);
        cfg.deadline = vpx::EncodingDeadline::Realtime;
        cfg.cpu_used = Some(match config.codec {
            RecordCodec::Vp8 => 10,
            _ => 8,
        });
        cfg.rate_control = vpx::RateControlMode::Vbr;
        cfg.lag_in_frames = None;
        let threads = std::thread::available_parallelism()
            .map(|n| (n.get() / 2).clamp(1, 4))
            .unwrap_or(2);
        cfg.threads = std::num::NonZeroUsize::new(threads);
        cfg.keyframe_interval = std::num::NonZeroUsize::new((config.fps * 2) as usize);
        cfg
    }

    /// ~2 Mb/s at 1280x800, scaled with the pixel count.
    fn target_bitrate(width: u32, height: u32) -> usize {
        ((width as usize * height as usize) * 2).max(500_000)
    }

    /// BGRA buffers take the palette with red and blue swapped.
    fn bgra_palette(palette: CursorPalette) -> CursorPalette {
        let swap = |c: Rgb| Rgb::new(c.b, c.g, c.r);
        CursorPalette {
            fill: swap(palette.fill),
            outline: swap(palette.outline),
        }
    }

    fn bgra(color: Rgb) -> Rgb {
        Rgb::new(color.b, color.g, color.r)
    }

    type Mux = webm::mux::Segment<BufWriter<std::fs::File>>;

    enum Muxer {
        Webm {
            segment: Mux,
            track: webm::mux::VideoTrack,
        },
        Mp4(Mp4Writer<BufWriter<std::fs::File>>),
    }

    /// libvpx encoder + WebM or MP4 container, VFR.
    struct Native {
        encoder: vpx::Encoder,
        timeline: MuxTimeline,
        muxer: Muxer,
        written: u64,
        max_bytes: u64,
        period_ms: u32,
    }

    /// The user's ffmpeg fed raw I420 at a constant frame rate.
    struct Ffmpeg {
        child: Child,
        stdin: Option<ChildStdin>,
        stderr: Arc<Mutex<String>>,
        period_ns: u64,
        last_slot: Option<u64>,
        last: Vec<u8>,
        part_path: PathBuf,
        limit_bytes: u64,
        checked: Instant,
    }

    enum Sink {
        Native(Box<Native>),
        Ffmpeg(Box<Ffmpeg>),
    }

    struct Ctx<'a> {
        counters: &'a RecordingCounters,
        limit: &'a mut Option<StopReason>,
    }

    impl Native {
        fn new(
            config: &RecordingConfig,
            width: u32,
            height: u32,
            file: &std::fs::File,
        ) -> Result<Self, String> {
            let encoder = vpx::Encoder::new(encoder_config(config, width, height))
                .map_err(|error| format!("libvpx init failed: {error}"))?;
            let file = file.try_clone().map_err(|error| error.to_string())?;
            let muxer = match config.format {
                RecordFormat::Webm => {
                    let writer = webm::mux::Writer::new(BufWriter::new(file));
                    let codec = match config.codec {
                        RecordCodec::Vp8 => webm::mux::VideoCodecId::VP8,
                        _ => webm::mux::VideoCodecId::VP9,
                    };
                    let builder = webm::mux::SegmentBuilder::new(writer)
                        .and_then(|b| b.set_writing_app("Nautaz Browser"))
                        .map_err(|error| format!("libwebm init failed: {error}"))?;
                    let (builder, track) = builder
                        .add_video_track(width, height, codec, None)
                        .map_err(|error| format!("libwebm track failed: {error}"))?;
                    Muxer::Webm {
                        segment: builder.build(),
                        track,
                    }
                }
                RecordFormat::Mp4 => Muxer::Mp4(
                    Mp4Writer::new(
                        BufWriter::new(file),
                        width,
                        height,
                        Vp9Params::bt709(width, height, config.fps),
                    )
                    .map_err(|error| format!("mp4 init failed: {error}"))?,
                ),
            };
            Ok(Self {
                encoder,
                timeline: MuxTimeline::new(config.fps),
                muxer,
                written: 0,
                max_bytes: config.max_bytes,
                period_ms: (1_000 / config.fps.max(1)).max(1),
            })
        }

        fn write_packets(&mut self, ctx: &mut Ctx<'_>) -> Result<(), String> {
            while let Some(packet) = self.encoder.next_frame() {
                let ts = self.timeline.next_packet_ns();
                let data = packet.data();
                if ctx.limit.is_some() {
                    continue;
                }
                // MP4 keeps room for its index (moov) on top of the container reserve.
                let index = match &self.muxer {
                    Muxer::Mp4(writer) => mp4_index_estimate(writer.samples() as u64 + 1),
                    Muxer::Webm { .. } => 0,
                };
                if !quota_allows(self.written + index, data.len() as u64, self.max_bytes) {
                    *ctx.limit = Some(StopReason::MaxBytes);
                    continue;
                }
                match &mut self.muxer {
                    Muxer::Webm { segment, track } => segment
                        .add_frame(*track, data, ts, packet.is_keyframe())
                        .map_err(|error| format!("libwebm add_frame failed: {error}"))?,
                    Muxer::Mp4(writer) => writer
                        .add_sample(data, ts / 1_000_000, packet.is_keyframe())
                        .map_err(|error| format!("mp4 write failed: {error}"))?,
                }
                self.written += data.len() as u64;
                ctx.counters.bytes.store(self.written, Ordering::Relaxed);
                ctx.counters.encoded.fetch_add(1, Ordering::Relaxed);
                ctx.counters.last_ts_ns.store(ts, Ordering::Relaxed);
            }
            Ok(())
        }

        fn encode(
            &mut self,
            image: &YuvPlanarImageMut<u8>,
            ts_ns: u64,
            ctx: &mut Ctx<'_>,
        ) -> Result<(), String> {
            self.timeline.push_capture(ts_ns);
            self.encoder
                .encode(
                    &vpx::ImageData::I420 {
                        y: image.y_plane.borrow(),
                        u: image.u_plane.borrow(),
                        v: image.v_plane.borrow(),
                    },
                    &vpx::EncodeOptions {
                        force_keyframe: false,
                    },
                )
                .map_err(|e| format!("libvpx encode failed: {e}"))?;
            self.write_packets(ctx)
        }

        /// Flush the encoder and close the container; returns the declared duration.
        fn finish(mut self, ctx: &mut Ctx<'_>, flush: bool) -> Result<u64, String> {
            if flush {
                self.encoder
                    .finish()
                    .map_err(|e| format!("libvpx finish failed: {e}"))?;
                self.write_packets(ctx)?;
            }
            if ctx.counters.encoded.load(Ordering::Relaxed) == 0 {
                return Ok(0);
            }
            let (file, duration_ms) = match self.muxer {
                Muxer::Webm { segment, .. } => {
                    let duration_ms = self.timeline.duration_ms();
                    let file = segment
                        .finalize(Some(duration_ms))
                        .map_err(|_| "libwebm finalize failed".to_string())?
                        .into_inner();
                    (file, duration_ms)
                }
                Muxer::Mp4(writer) => {
                    let duration_ms = writer.duration_ms(self.period_ms);
                    let file = writer
                        .finish(self.period_ms)
                        .map_err(|e| format!("mp4 finalize failed: {e}"))?;
                    (file, duration_ms)
                }
            };
            let mut file = file;
            file.flush().map_err(|e| e.to_string())?;
            file.into_inner()
                .map_err(|e| e.to_string())?
                .sync_all()
                .map_err(|e| e.to_string())?;
            Ok(duration_ms)
        }
    }

    impl Ffmpeg {
        fn spawn(
            config: &RecordingConfig,
            encoder: &str,
            width: u32,
            height: u32,
            part_path: &Path,
        ) -> Result<Self, String> {
            let info = nautaz_runtime::ffmpeg::detect();
            let program = info
                .path
                .as_deref()
                .ok_or_else(|| "ffmpeg is not available".to_string())?;
            let limit_bytes = config
                .max_bytes
                .saturating_sub(RECORD_CONTAINER_RESERVE_BYTES);
            let args = nautaz_runtime::ffmpeg::h264_args(
                encoder,
                width,
                height,
                config.fps,
                target_bitrate(width, height) as u64,
                limit_bytes,
                part_path,
            );
            let mut child = std::process::Command::new(program)
                .args(&args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|error| format!("cannot start ffmpeg ({program}): {error}"))?;
            let stdin = child.stdin.take();
            let stderr = Arc::new(Mutex::new(String::new()));
            if let Some(mut pipe) = child.stderr.take() {
                let sink = stderr.clone();
                let _ = std::thread::Builder::new()
                    .name("nautaz-ffmpeg-err".into())
                    .spawn(move || {
                        let mut buffer = [0u8; 1024];
                        while let Ok(read) = pipe.read(&mut buffer) {
                            if read == 0 {
                                break;
                            }
                            let mut text = sink.lock().unwrap();
                            text.push_str(&String::from_utf8_lossy(&buffer[..read]));
                            if text.len() > 4096 {
                                let cut = text.len() - 4096;
                                let cut = (cut..text.len())
                                    .find(|i| text.is_char_boundary(*i))
                                    .unwrap_or(text.len());
                                text.drain(..cut);
                            }
                        }
                    });
            }
            Ok(Self {
                child,
                stdin,
                stderr,
                period_ns: 1_000_000_000 / u64::from(config.fps.max(1)),
                last_slot: None,
                last: Vec::new(),
                part_path: part_path.to_path_buf(),
                limit_bytes,
                checked: Instant::now(),
            })
        }

        fn stderr_tail(&self) -> String {
            self.stderr.lock().unwrap().trim().to_string()
        }

        fn write_last(&mut self) -> Result<(), String> {
            let Some(stdin) = self.stdin.as_mut() else {
                return Ok(());
            };
            stdin
                .write_all(&self.last)
                .map_err(|error| format!("ffmpeg stopped reading frames: {error}"))
        }

        fn check_size(&mut self, ctx: &mut Ctx<'_>) {
            if self.checked.elapsed() < Duration::from_millis(250) {
                return;
            }
            self.checked = Instant::now();
            if let Ok(meta) = std::fs::metadata(&self.part_path) {
                ctx.counters.bytes.store(meta.len(), Ordering::Relaxed);
                if meta.len() >= self.limit_bytes {
                    *ctx.limit = Some(StopReason::MaxBytes);
                }
            }
        }

        fn encode(
            &mut self,
            image: &YuvPlanarImageMut<u8>,
            ts_ns: u64,
            ctx: &mut Ctx<'_>,
        ) -> Result<(), String> {
            let slot = (ts_ns + self.period_ns / 2) / self.period_ns;
            self.last.clear();
            self.last.extend_from_slice(image.y_plane.borrow());
            self.last.extend_from_slice(image.u_plane.borrow());
            self.last.extend_from_slice(image.v_plane.borrow());
            match self.last_slot {
                // Same slot as the previous picture: the newer one is written at the next.
                Some(last) if slot <= last => return Ok(()),
                Some(last) => {
                    for _ in last + 1..slot {
                        self.write_last()?;
                    }
                }
                None => {}
            }
            self.write_last()?;
            self.last_slot = Some(slot);
            ctx.counters.encoded.fetch_add(1, Ordering::Relaxed);
            ctx.counters.last_ts_ns.store(ts_ns, Ordering::Relaxed);
            self.check_size(ctx);
            Ok(())
        }

        /// Repeat the last picture up to the slot before `now_ns` (constant frame rate).
        fn idle(&mut self, now_ns: u64, ctx: &mut Ctx<'_>) -> Result<(), String> {
            let Some(last) = self.last_slot else {
                return Ok(());
            };
            let target = (now_ns / self.period_ns).saturating_sub(1);
            for slot in last + 1..=target {
                self.write_last()?;
                self.last_slot = Some(slot);
            }
            self.check_size(ctx);
            Ok(())
        }

        fn finish(mut self, end_ns: u64) -> Result<u64, String> {
            let written = match self.last_slot {
                Some(last) => {
                    let end = end_ns / self.period_ns;
                    for slot in last + 1..=end {
                        if self.write_last().is_err() {
                            break;
                        }
                        self.last_slot = Some(slot);
                    }
                    true
                }
                None => false,
            };
            drop(self.stdin.take());
            let started = Instant::now();
            let status = loop {
                match self.child.try_wait() {
                    Ok(Some(status)) => break status,
                    Ok(None) if started.elapsed() > Duration::from_secs(60) => {
                        let _ = self.child.kill();
                        let _ = self.child.wait();
                        return Err("ffmpeg did not finish in 60 s".into());
                    }
                    Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                    Err(error) => return Err(error.to_string()),
                }
            };
            // Give the stderr reader a moment to collect the tail.
            std::thread::sleep(Duration::from_millis(20));
            if !status.success() {
                return Err(format!("ffmpeg failed ({status}): {}", self.stderr_tail()));
            }
            Ok(if written {
                (self.last_slot.unwrap_or(0) + 1) * self.period_ns / 1_000_000
            } else {
                0
            })
        }
    }

    impl Sink {
        fn encode(
            &mut self,
            image: &YuvPlanarImageMut<u8>,
            ts_ns: u64,
            ctx: &mut Ctx<'_>,
        ) -> Result<(), String> {
            match self {
                Self::Native(native) => native.encode(image, ts_ns, ctx),
                Self::Ffmpeg(ffmpeg) => ffmpeg.encode(image, ts_ns, ctx),
            }
        }
        fn idle(&mut self, now_ns: u64, ctx: &mut Ctx<'_>) -> Result<(), String> {
            match self {
                Self::Native(_) => Ok(()),
                Self::Ffmpeg(ffmpeg) => ffmpeg.idle(now_ns, ctx),
            }
        }
    }

    /// Manrope captions in a Tinta chip at the bottom center.
    struct Captions {
        font: FontRef<'static>,
        scale: PxScale,
        background: Rgb,
        text: Rgb,
    }
    impl Captions {
        fn new(height: u32) -> Option<Self> {
            let font = FontRef::try_from_slice(CAPTION_FONT).ok()?;
            let overlay = nautaz_theme::RECORDING_OVERLAY;
            Some(Self {
                font,
                scale: PxScale::from((height as f32 / 36.0).clamp(14.0, 26.0)),
                background: bgra(overlay.caption_background),
                text: bgra(overlay.caption_text),
            })
        }

        fn draw(&self, buffer: &mut [u8], width: u32, height: u32, text: &str) {
            let scaled = self.font.as_scaled(self.scale);
            let mut glyphs = Vec::new();
            let mut x = 0.0f32;
            let mut previous = None;
            for c in text.chars() {
                let id = scaled.glyph_id(c);
                if let Some(previous) = previous {
                    x += scaled.kern(previous, id);
                }
                glyphs.push(id.with_scale_and_position(self.scale, point(x, scaled.ascent())));
                x += scaled.h_advance(id);
                previous = Some(id);
            }
            let text_height = (scaled.ascent() - scaled.descent()).ceil() as u32;
            let rect = caption_rect(width, height, x.ceil() as u32, text_height);
            fill_rounded_rect(buffer, width, height, rect, 8.0, self.background, 0.9);
            let origin = (rect.0 + 14, rect.1 + 8);
            for glyph in glyphs {
                let Some(outline) = self.font.outline_glyph(glyph) else {
                    continue;
                };
                let bounds = outline.px_bounds();
                outline.draw(|gx, gy, coverage| {
                    let px = origin.0 + bounds.min.x as i32 + gx as i32;
                    let py = origin.1 + bounds.min.y as i32 + gy as i32;
                    // Clip to the chip so a long caption never spills over the page.
                    if px < rect.0 + rect.2 as i32 - 6 {
                        blend_pixel(buffer, width, height, px, py, self.text, coverage);
                    }
                });
            }
        }
    }

    /// The overlay drawer of one recording.
    struct Painter {
        timeline: OverlayTimeline,
        palette: OverlayPalette,
        cursor_palette: CursorPalette,
        captions: Option<Captions>,
        cursor: bool,
        actions: bool,
    }
    impl Painter {
        /// Draws the scene at `t_ms` into `scratch` (a copy of `clean`); `false` when there
        /// is nothing to draw and `clean` can be used as is.
        fn paint(
            &self,
            clean: &[u8],
            scratch: &mut Vec<u8>,
            width: u32,
            height: u32,
            t_ms: u64,
        ) -> bool {
            let scene = self.timeline.scene(t_ms, self.cursor, self.actions);
            if scene.is_empty() {
                return false;
            }
            scratch.clear();
            scratch.extend_from_slice(clean);
            draw_overlay_shapes(scratch, width, height, &scene.shapes, self.palette);
            if let (Some(text), Some(captions)) = (&scene.caption, &self.captions) {
                captions.draw(scratch, width, height, text);
            }
            if let Some((x, y)) = scene.cursor {
                overlay_agent_cursor(scratch, width, height, x, y, self.cursor_palette);
            }
            true
        }
    }

    fn run_worker(job: Job, ready: SyncSender<Result<(), String>>) -> Outcome {
        let Job {
            config,
            encoder,
            width,
            height,
            started,
            frames,
            marks,
            recycle,
            counters,
            control,
            file,
            part_path,
            final_path,
            space,
            recording_id,
            locale,
        } = job;
        let fail = |message: String| Outcome {
            reason: StopReason::Error,
            wall_ms: started.elapsed().as_millis() as u64,
            duration_ms: 0,
            file_bytes: None,
            path: None,
            sha256: None,
            error: Some(message),
        };
        let setup = match (&encoder, config.codec) {
            (Some(encoder), RecordCodec::H264) => {
                Ffmpeg::spawn(&config, encoder, width, height, &part_path)
                    .map(|ffmpeg| Sink::Ffmpeg(Box::new(ffmpeg)))
            }
            (None, RecordCodec::H264) => Err("no ffmpeg H.264 encoder".to_string()),
            _ => Native::new(&config, width, height, &file)
                .map(|native| Sink::Native(Box::new(native))),
        };
        let mut sink = match setup {
            Ok(sink) => {
                let _ = ready.send(Ok(()));
                sink
            }
            Err(message) => {
                let _ = ready.send(Err(message.clone()));
                return fail(message);
            }
        };
        drop(file);

        let deadline = started + Duration::from_millis(config.max_duration_ms);
        let period = Duration::from_nanos(1_000_000_000 / u64::from(config.fps.max(1)));
        let mut painter = Painter {
            timeline: OverlayTimeline::new(width, height),
            palette: nautaz_theme::RECORDING_OVERLAY.palette.swapped(),
            cursor_palette: bgra_palette(nautaz_theme::AGENT_CURSOR),
            captions: config.actions.then(|| Captions::new(height)).flatten(),
            cursor: config.cursor,
            actions: config.actions,
        };
        let mut image = YuvPlanarImageMut::<u8>::alloc(width, height, YuvChromaSubsampling::Yuv420);
        let mut clean: Option<Vec<u8>> = None;
        let mut scratch = Vec::new();
        let mut last_emit: Option<u64> = None;
        let mut overlay_dirty = false;
        let mut limit: Option<StopReason> = None;
        let mut error: Option<String> = None;
        // Spec 019: wall clock -> video time (idle pauses cut); `last_video` is the video
        // time of the last encoded picture.
        let mut idle = IdleCompactor::new(config.idle, config.idle_threshold_ms);
        let mut last_video: Option<u64> = None;

        // Every agent action is activity: it ends a pause at the time it happened.
        let drain = |painter: &mut Painter, idle: &mut IdleCompactor| {
            while let Ok((at, mark)) = marks.try_recv() {
                painter.timeline.push(at, mark);
                idle.activity(at.saturating_mul(1_000_000));
            }
        };
        let publish = |idle: &IdleCompactor| {
            counters
                .idle_skipped_ns
                .store(idle.skipped_ns(), Ordering::Relaxed);
            counters.idle_skips.store(idle.skips(), Ordering::Relaxed);
        };

        // One picture: the clean frame with the overlay of wall time `wall_ns` (marks are
        // stamped on the wall clock), encoded at video time `ts_ns`.
        let emit = |clean: &[u8],
                    wall_ns: u64,
                    ts_ns: u64,
                    painter: &Painter,
                    scratch: &mut Vec<u8>,
                    image: &mut YuvPlanarImageMut<u8>,
                    sink: &mut Sink,
                    limit: &mut Option<StopReason>|
         -> Result<bool, String> {
            let begin = Instant::now();
            let t_ms = wall_ns / 1_000_000;
            let drawn = config.overlay() && painter.paint(clean, scratch, width, height, t_ms);
            let source: &[u8] = if drawn { scratch } else { clean };
            yuv::bgra_to_yuv420(
                image,
                source,
                width * 4,
                YuvRange::Limited,
                YuvStandardMatrix::Bt709,
                YuvConversionMode::Balanced,
            )
            .map_err(|e| format!("BGRA->I420 failed: {e:?}"))?;
            let mut ctx = Ctx {
                counters: &counters,
                limit,
            };
            sink.encode(image, ts_ns, &mut ctx)?;
            counters.record_encode_time(begin.elapsed().as_nanos() as u64);
            Ok(config.overlay() && painter.timeline.animating(t_ms))
        };

        loop {
            let mut wait = deadline
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(100));
            let now_ns = started.elapsed().as_nanos() as u64;
            if config.overlay() && (overlay_dirty || painter.timeline.animating(now_ns / 1_000_000))
            {
                // Wake up for the next fps slot while something moves on the overlay.
                let next = last_emit.map_or(now_ns, |last| last + period.as_nanos() as u64);
                wait = wait.min(
                    Duration::from_nanos(next.saturating_sub(now_ns)).max(Duration::from_millis(1)),
                );
            }
            match frames.recv_timeout(wait) {
                Ok(frame) => {
                    drain(&mut painter, &mut idle);
                    let wall = frame.ts_ns;
                    // Spec 019: a repaint is activity when enough pixels changed (or the
                    // overlay moves); identical or tiny repaints (a blinking caret) are
                    // kept inside the hold and dropped once the pause is being cut.
                    let overlay_active = config.overlay()
                        && (overlay_dirty || painter.timeline.animating(wall / 1_000_000));
                    let change = clean.as_deref().map_or(FrameChange::Major, |previous| {
                        frame_change(previous, &frame.bgra, IDLE_MINOR_CHANGE_PIXELS)
                    });
                    let video = if change == FrameChange::Major || overlay_active {
                        Some(idle.activity(wall))
                    } else {
                        idle.quiet(wall)
                    };
                    publish(&idle);
                    let Some(ts) = video else {
                        counters.idle_dropped.fetch_add(1, Ordering::Relaxed);
                        let _ = recycle.try_send(frame.bgra);
                        continue;
                    };
                    if let Some(old) = clean.replace(frame.bgra) {
                        let _ = recycle.try_send(old);
                    }
                    match emit(
                        clean.as_deref().unwrap_or_default(),
                        wall,
                        ts,
                        &painter,
                        &mut scratch,
                        &mut image,
                        &mut sink,
                        &mut limit,
                    ) {
                        Ok(animating) => {
                            overlay_dirty = animating;
                            last_emit = Some(last_emit.map_or(wall, |last| last.max(wall)));
                            last_video = Some(last_video.map_or(ts, |last| last.max(ts)));
                        }
                        Err(e) => {
                            error = Some(e);
                            break;
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    if Instant::now() >= deadline {
                        limit = Some(StopReason::MaxDuration);
                        break;
                    }
                    drain(&mut painter, &mut idle);
                    let now_ns = started.elapsed().as_nanos() as u64;
                    let due =
                        last_emit.is_none_or(|last| now_ns >= last + period.as_nanos() as u64);
                    let wanted = config.overlay()
                        && (overlay_dirty || painter.timeline.animating(now_ns / 1_000_000));
                    if wanted
                        && due
                        && let Some(frame) = clean.as_deref()
                    {
                        // The overlay moving is activity too.
                        let ts = idle.activity(now_ns);
                        publish(&idle);
                        match emit(
                            frame,
                            now_ns,
                            ts,
                            &painter,
                            &mut scratch,
                            &mut image,
                            &mut sink,
                            &mut limit,
                        ) {
                            Ok(animating) => {
                                counters.synthesized.fetch_add(1, Ordering::Relaxed);
                                overlay_dirty = animating;
                                last_emit = Some(now_ns);
                                last_video = Some(last_video.map_or(ts, |last| last.max(ts)));
                            }
                            Err(e) => {
                                error = Some(e);
                                break;
                            }
                        }
                    } else {
                        let mut ctx = Ctx {
                            counters: &counters,
                            limit: &mut limit,
                        };
                        // H.264 (constant frame rate) repeats the last picture only up to
                        // the video time, which stops at the end of the hold while idle.
                        if let Err(e) = sink.idle(idle.video_now(now_ns), &mut ctx) {
                            error = Some(e);
                            break;
                        }
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if limit.is_some() {
                break;
            }
        }
        control.finished.store(true, Ordering::Relaxed);
        if let Some(reason) = limit {
            control.request(reason);
        }
        // Frames still queued after a limit or an error are never written.
        drop(recycle);
        let mut leftover = 0;
        while frames.try_recv().is_ok() {
            leftover += 1;
        }
        counters
            .dropped_limit
            .fetch_add(leftover, Ordering::Relaxed);
        drop(frames);
        drain(&mut painter, &mut idle);

        // Spec 019: the video does not end abruptly on the last action. Its last picture
        // is repeated at the end chosen by the compactor: the tail of `record stop` (or the
        // normal hold) after the last activity, never more than the real time since it.
        // Never past the wall-clock limit, even when the worker noticed it late.
        let wall_end = (started.elapsed().as_nanos() as u64)
            .min(config.max_duration_ms.saturating_mul(1_000_000));
        let tail_ns = control.tail_ns.load(Ordering::Relaxed);
        let video_end = idle.end(wall_end, tail_ns);
        if error.is_none()
            && limit != Some(StopReason::MaxBytes)
            && let (Some(frame), Some(last)) = (clean.as_deref(), last_video)
            && video_end > last + period.as_nanos() as u64
        {
            match emit(
                frame,
                wall_end,
                video_end,
                &painter,
                &mut scratch,
                &mut image,
                &mut sink,
                &mut limit,
            ) {
                Ok(_) => {
                    counters.synthesized.fetch_add(1, Ordering::Relaxed);
                    last_video = Some(video_end);
                }
                Err(e) => error = Some(e),
            }
        }
        publish(&idle);
        control.tailing.store(false, Ordering::Relaxed);

        let end_ns = last_video.unwrap_or(0) + period.as_nanos() as u64;
        let finished = {
            let mut ctx = Ctx {
                counters: &counters,
                limit: &mut limit,
            };
            match sink {
                Sink::Native(native) => native.finish(&mut ctx, error.is_none()),
                Sink::Ffmpeg(ffmpeg) => ffmpeg.finish(end_ns),
            }
        };
        let duration_ms = match finished {
            Ok(duration) => duration,
            Err(message) => {
                error.get_or_insert(message);
                0
            }
        };
        let reason = if error.is_some() {
            StopReason::Error
        } else {
            control.reason().unwrap_or(StopReason::Requested)
        };
        let encoded = counters.encoded.load(Ordering::Relaxed);
        if encoded == 0 || (error.is_some() && duration_ms == 0) {
            let _ = std::fs::remove_file(&part_path);
            return Outcome {
                reason,
                wall_ms: wall_end / 1_000_000,
                duration_ms: 0,
                file_bytes: None,
                path: None,
                sha256: None,
                error: Some(error.unwrap_or_else(|| "no frame was encoded".into())),
            };
        }
        if let Err(message) = std::fs::rename(&part_path, &final_path).map_err(|e| e.to_string()) {
            return Outcome {
                reason: StopReason::Error,
                wall_ms: wall_end / 1_000_000,
                duration_ms,
                file_bytes: None,
                path: Some(part_path.display().to_string()),
                sha256: None,
                error: Some(error.unwrap_or(message)),
            };
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&final_path, std::fs::Permissions::from_mode(0o600));
        }
        let (file_bytes, sha256) = match sha256_file(&final_path) {
            Ok((bytes, hash)) => (Some(bytes), Some(hash)),
            Err(_) => (None, None),
        };
        let outcome = Outcome {
            reason,
            wall_ms: wall_end / 1_000_000,
            duration_ms,
            file_bytes,
            path: Some(final_path.display().to_string()),
            sha256,
            error,
        };
        write_sidecar(
            &Sidecar {
                recording_id: &recording_id,
                space: &space,
                config: &config,
                encoder: encoder.as_deref(),
                width,
                height,
                counters: &counters,
                control: &control,
                timeline: &painter.timeline,
                locale,
                final_path: &final_path,
            },
            &outcome,
        );
        outcome
    }

    /// `<id>.json` next to the video: configuration, counters, the overlay log (captions
    /// as drawn, already redacted) and the stop reason.
    struct Sidecar<'a> {
        recording_id: &'a str,
        space: &'a str,
        config: &'a RecordingConfig,
        encoder: Option<&'a str>,
        width: u32,
        height: u32,
        counters: &'a RecordingCounters,
        control: &'a Control,
        timeline: &'a OverlayTimeline,
        locale: CaptionLocale,
        final_path: &'a Path,
    }

    fn write_sidecar(job: &Sidecar<'_>, outcome: &Outcome) {
        let sidecar = json!({
            "id": job.recording_id,
            "space": job.space,
            "config": job.config,
            "format": job.config.format,
            "codec": job.config.codec,
            "encoder": job.encoder,
            "width": job.width,
            "height": job.height,
            "durationMs": outcome.duration_ms,
            "wallMs": outcome.wall_ms,
            "idle": {
                "mode": job.config.idle,
                "thresholdMs": job.config.idle_threshold_ms,
                "holdMs": nautaz_protocol::IDLE_HOLD_MS.min(job.config.idle_threshold_ms),
                "skippedMs": job.counters.idle_skipped_ns.load(Ordering::Relaxed) / 1_000_000,
                "skips": job.counters.idle_skips.load(Ordering::Relaxed),
                "droppedFrames": job.counters.idle_dropped.load(Ordering::Relaxed),
            },
            "tailMs": job.control.tail_ns.load(Ordering::Relaxed) / 1_000_000,
            "counts": job.counters.snapshot(),
            "overlay": {
                "cursor": job.config.cursor,
                "actions": job.config.actions,
                "captionLocale": job.locale,
                "captions": job.timeline.captions(),
                "marks": job.timeline.counts(),
                "marksDropped": job.control.marks_dropped.load(Ordering::Relaxed),
                "synthesizedFrames": job.counters.synthesized.load(Ordering::Relaxed),
            },
            "fileBytes": outcome.file_bytes,
            "stopReason": outcome.reason,
            "sha256": outcome.sha256,
            "path": outcome.path,
            "error": outcome.error,
        });
        let path = job.final_path.with_extension("json");
        if let Ok(mut file) = create_private_file(&path) {
            let _ = file.write_all(sidecar.to_string().as_bytes());
        }
    }

    fn sha256_file(path: &Path) -> std::io::Result<(u64, String)> {
        let mut file = std::fs::File::open(path)?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; 64 * 1024];
        let mut total = 0u64;
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
            total += read as u64;
        }
        let hash = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Ok((total, hash))
    }

    fn create_private_file(path: &Path) -> std::io::Result<std::fs::File> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).read(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(path)
    }
}

pub use backend::SpaceRecorder;
use backend::{start, stop};
