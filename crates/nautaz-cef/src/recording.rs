//! F31 on-demand WebM recording of one space.
//!
//! `on_paint` (CEF UI thread) only applies the fps filter, copies the BGRA frame into a
//! pooled buffer and `try_send`s it into a bounded queue; a full queue drops and counts.
//! A dedicated worker thread per recording converts BGRA->I420 (`yuv`), encodes with
//! statically linked libvpx (`shiguredo_libvpx`) and muxes with libwebm (`webm`) using
//! the real capture timestamps (VFR). Without the `recording` feature every action
//! answers `RECORDING_UNAVAILABLE` and no codec is linked.

use crate::engine::Shared;
use nautaz_protocol::{
    Command, CommandError, MAX_CONCURRENT_RECORDINGS, MAX_RECORD_DURATION_MS, MAX_RECORD_FPS,
    MAX_RECORD_HEIGHT, MAX_RECORD_WIDTH, MIN_RECORD_FPS, RECORD_QUEUE_CAPACITY, RecordAction,
    RecordCodec, RecordingStatus, StopReason, parse_record_request, unix_time_ms,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// `<NAUTAZ_ARTIFACTS or ./artifacts>/recordings`, absolute.
pub fn recordings_dir() -> PathBuf {
    let artifacts = std::env::var_os("NAUTAZ_ARTIFACTS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("artifacts"));
    let dir = artifacts.join("recordings");
    std::path::absolute(&dir).unwrap_or(dir)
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

/// Adds the `record` command and the `recording` block to `capabilities`.
pub fn with_capabilities(mut capabilities: Value) -> Value {
    if let Some(commands) = capabilities["commands"].as_array_mut() {
        commands.push(json!("record"));
    }
    let codecs: Vec<&str> = if available() {
        RecordCodec::ALL
            .iter()
            .map(|codec| codec.as_str())
            .collect()
    } else {
        Vec::new()
    };
    capabilities["recording"] = json!({
        "available": available(),
        "container": "webm",
        "codecs": codecs,
        "defaultCodec": if available() { json!("vp8") } else { Value::Null },
        "backend": if available() { json!("libvpx (static) + libwebm") } else { Value::Null },
        "fps": {"min": MIN_RECORD_FPS, "max": MAX_RECORD_FPS, "default": nautaz_protocol::DEFAULT_RECORD_FPS},
        "timeline": "vfr-real-timestamps",
        "defaultMaxDurationMs": nautaz_protocol::DEFAULT_RECORD_MAX_DURATION_MS,
        "maxDurationMs": MAX_RECORD_DURATION_MS,
        "defaultMaxBytes": nautaz_protocol::DEFAULT_RECORD_MAX_BYTES,
        "maxBytes": nautaz_protocol::MAX_RECORD_BYTES,
        "maxWidth": MAX_RECORD_WIDTH,
        "maxHeight": MAX_RECORD_HEIGHT,
        "maxConcurrent": MAX_CONCURRENT_RECORDINGS,
        "queueFrames": RECORD_QUEUE_CAPACITY,
        "cursor": "optional",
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
    let Command::Record {
        space,
        action,
        fps,
        codec,
        max_duration_ms,
        max_bytes,
        cursor,
        lease,
    } = command
    else {
        return Err(CommandError::invalid_argument("not a record command"));
    };
    let request = parse_record_request(
        &action,
        fps,
        codec.as_deref(),
        max_duration_ms,
        max_bytes,
        cursor,
    )?;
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
        RecordAction::Stop => stop(shared, StopReason::Requested),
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
        let _ = stop(shared, reason);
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
        pub fn on_paint(
            &mut self,
            _bgra: &[u8],
            _width: u32,
            _height: u32,
            _cursor: Option<(i32, i32)>,
        ) {
        }
        pub fn is_active(&self) -> bool {
            false
        }
        pub fn poll(&mut self) -> Option<RecordingStatus> {
            None
        }
    }
    pub fn start(_shared: &Shared, _config: RecordingConfig) -> Result<Value, CommandError> {
        Err(unavailable())
    }
    pub fn stop(_shared: &Shared, _reason: StopReason) -> Result<Value, CommandError> {
        Err(unavailable())
    }
}

#[cfg(feature = "recording")]
mod backend {
    use super::*;
    use nautaz_protocol::{
        CursorPalette, FramePacer, FrameSender, MuxTimeline, Offer, PaceDecision,
        RECORD_STOP_TIMEOUT_MS, RecordingConfig, RecordingCounters, Rgb, frame_queue,
        overlay_agent_cursor, quota_allows, record_dimensions,
    };
    use sha2::{Digest, Sha256};
    use shiguredo_libvpx as vpx;
    use std::io::{BufWriter, Read, Write};
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, sync_channel};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    use yuv::{
        YuvChromaSubsampling, YuvConversionMode, YuvPlanarImageMut, YuvRange, YuvStandardMatrix,
    };

    struct CapturedFrame {
        ts_ns: u64,
        bgra: Vec<u8>,
        cursor: Option<(i32, i32)>,
    }

    /// Shared between the producer and the worker.
    #[derive(Default)]
    struct Control {
        reason: Mutex<Option<StopReason>>,
        finished: AtomicBool,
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
        duration_ms: u64,
        file_bytes: Option<u64>,
        path: Option<String>,
        sha256: Option<String>,
        error: Option<String>,
    }

    struct Active {
        id: String,
        config: RecordingConfig,
        width: u32,
        height: u32,
        started: Instant,
        started_at: u64,
        pacer: FramePacer,
        sender: Option<FrameSender<CapturedFrame>>,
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
                codec: self.config.codec,
                fps: self.config.fps,
                width: self.width,
                height: self.height,
                cursor: self.config.cursor,
                max_duration_ms: self.config.max_duration_ms,
                max_bytes: self.config.max_bytes,
                started_at: self.started_at,
                elapsed_ms: self.started.elapsed().as_millis() as u64,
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
    }

    impl SpaceRecorder {
        pub fn is_active(&self) -> bool {
            self.active.is_some()
        }

        /// CEF UI thread: fps filter, one copy, non-blocking enqueue. Never encodes.
        pub fn on_paint(
            &mut self,
            bgra: &[u8],
            width: u32,
            height: u32,
            cursor: Option<(i32, i32)>,
        ) {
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
                        cursor,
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
        create_private_dir(&dir).map_err(|error| {
            CommandError::new(
                "RECORDING_IO",
                format!("cannot create {}: {error}", dir.display()),
            )
        })?;
        let id = uuid::Uuid::new_v4().to_string();
        let final_path = dir.join(format!("{id}.webm"));
        let part_path = dir.join(format!("{id}.webm.part"));
        let file = create_private_file(&part_path).map_err(|error| {
            CommandError::new(
                "RECORDING_IO",
                format!("cannot create {}: {error}", part_path.display()),
            )
        })?;

        let counters = Arc::new(RecordingCounters::default());
        let control = Arc::new(Control::default());
        let (sender, frames) = frame_queue(RECORD_QUEUE_CAPACITY, counters.clone());
        let (recycle_tx, recycle) = sync_channel(RECORD_QUEUE_CAPACITY + 1);
        let (done_tx, done) = sync_channel(1);
        let (ready_tx, ready) = sync_channel(1);
        let started = Instant::now();
        let job = Job {
            config,
            width,
            height,
            started,
            frames,
            recycle: recycle_tx,
            counters: counters.clone(),
            control: control.clone(),
            file,
            part_path: part_path.clone(),
            final_path,
            space: surface.state.id.clone(),
            recording_id: id.clone(),
        };
        std::thread::Builder::new()
            .name(format!("nautaz-record-{}", &id[..8]))
            .spawn(move || {
                let outcome = run_worker(job, ready_tx);
                let _ = done_tx.send(outcome);
            })
            .map_err(|error| CommandError::new("RECORDING_IO", error.to_string()))?;
        match ready.recv_timeout(Duration::from_millis(RECORD_STOP_TIMEOUT_MS)) {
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
            width,
            height,
            started,
            started_at: unix_time_ms(),
            pacer: FramePacer::new(config.fps, config.max_duration_ms),
            sender: Some(sender),
            counters,
            control,
            recycle,
            done,
        };
        // Frame 0 is the latest painted frame, so a static page still yields a video.
        let (frame_width, frame_height) = (surface.frame.width, surface.frame.height);
        let cursor = surface.state.cursor;
        if let PaceDecision::Capture { ts_ns } = active.pacer.admit(0) {
            let bgra = active.copy_frame(&surface.frame.bgra, frame_width, frame_height);
            if let Some(sender) = &active.sender {
                sender.offer(CapturedFrame {
                    ts_ns,
                    bgra,
                    cursor,
                });
            }
        }
        let view = active.view("recording", None);
        surface.recording.active = Some(active);
        surface.state.recording = Some(view.clone());
        Ok(json!({"recording": view}))
    }

    pub fn stop(shared: &Shared, reason: StopReason) -> Result<Value, CommandError> {
        let done = {
            let mut surface = shared.lock().unwrap();
            let Some(active) = surface.recording.active.as_mut() else {
                return match surface.state.recording.clone() {
                    // Already autostopped (duration/quota): return that result once more.
                    Some(view) if view.state == "stopped" => Ok(json!({"recording": view})),
                    _ => Err(CommandError::new(
                        "NO_RECORDING",
                        "this space is not recording",
                    )),
                };
            };
            active.control.request(reason);
            // Dropping the sender lets the worker drain the queue and finalize.
            active.sender = None;
            std::mem::replace(&mut active.done, sync_channel(1).1)
        };
        // Wait outside the surface lock; the worker never touches the surface.
        let outcome = done.recv_timeout(Duration::from_millis(RECORD_STOP_TIMEOUT_MS));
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
                    "finalization still running after {RECORD_STOP_TIMEOUT_MS} ms"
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
        width: u32,
        height: u32,
        started: Instant,
        frames: Receiver<CapturedFrame>,
        recycle: SyncSender<Vec<u8>>,
        counters: Arc<RecordingCounters>,
        control: Arc<Control>,
        file: std::fs::File,
        part_path: PathBuf,
        final_path: PathBuf,
        space: String,
        recording_id: String,
    }

    fn encoder_config(config: &RecordingConfig, width: u32, height: u32) -> vpx::EncoderConfig {
        let codec = match config.codec {
            RecordCodec::Vp8 => vpx::CodecConfig::Vp8(vpx::Vp8Config::default()),
            RecordCodec::Vp9 => vpx::CodecConfig::Vp9(vpx::Vp9Config {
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
        // ~2 Mb/s at 1280x800, scaled with the pixel count.
        cfg.target_bitrate = ((width as usize * height as usize) * 2).max(500_000);
        cfg.deadline = vpx::EncodingDeadline::Realtime;
        cfg.cpu_used = Some(match config.codec {
            RecordCodec::Vp8 => 10,
            RecordCodec::Vp9 => 8,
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

    /// BGRA buffers take the palette with red and blue swapped.
    fn bgra_palette(palette: CursorPalette) -> CursorPalette {
        let swap = |c: Rgb| Rgb::new(c.b, c.g, c.r);
        CursorPalette {
            fill: swap(palette.fill),
            outline: swap(palette.outline),
        }
    }

    type Mux = webm::mux::Segment<BufWriter<std::fs::File>>;

    fn run_worker(job: Job, ready: SyncSender<Result<(), String>>) -> Outcome {
        let Job {
            config,
            width,
            height,
            started,
            frames,
            recycle,
            counters,
            control,
            file,
            part_path,
            final_path,
            space,
            recording_id,
        } = job;
        let fail = |message: String| Outcome {
            reason: StopReason::Error,
            duration_ms: 0,
            file_bytes: None,
            path: None,
            sha256: None,
            error: Some(message),
        };
        let setup = (|| -> Result<(vpx::Encoder, Mux, webm::mux::VideoTrack), String> {
            let encoder = vpx::Encoder::new(encoder_config(&config, width, height))
                .map_err(|error| format!("libvpx init failed: {error}"))?;
            let file = file.try_clone().map_err(|error| error.to_string())?;
            let writer = webm::mux::Writer::new(BufWriter::new(file));
            let codec = match config.codec {
                RecordCodec::Vp8 => webm::mux::VideoCodecId::VP8,
                RecordCodec::Vp9 => webm::mux::VideoCodecId::VP9,
            };
            let builder = webm::mux::SegmentBuilder::new(writer)
                .and_then(|b| b.set_writing_app("Nautaz Browser"))
                .map_err(|error| format!("libwebm init failed: {error}"))?;
            let (builder, track) = builder
                .add_video_track(width, height, codec, None)
                .map_err(|error| format!("libwebm track failed: {error}"))?;
            Ok((encoder, builder.build(), track))
        })();
        let (mut encoder, mut segment, track) = match setup {
            Ok(parts) => {
                let _ = ready.send(Ok(()));
                parts
            }
            Err(message) => {
                let _ = ready.send(Err(message.clone()));
                return fail(message);
            }
        };
        drop(file);

        let deadline = started + Duration::from_millis(config.max_duration_ms);
        let palette = bgra_palette(nautaz_theme::AGENT_CURSOR);
        let mut image = YuvPlanarImageMut::<u8>::alloc(width, height, YuvChromaSubsampling::Yuv420);
        let mut timeline = MuxTimeline::new(config.fps);
        let mut written = 0u64;
        let mut limit: Option<StopReason> = None;
        let mut error: Option<String> = None;

        let mut write_packets = |encoder: &mut vpx::Encoder,
                                 segment: &mut Mux,
                                 timeline: &mut MuxTimeline,
                                 limit: &mut Option<StopReason>|
         -> Result<(), String> {
            while let Some(packet) = encoder.next_frame() {
                let ts = timeline.next_packet_ns();
                let data = packet.data();
                if limit.is_some() {
                    continue;
                }
                if !quota_allows(written, data.len() as u64, config.max_bytes) {
                    *limit = Some(StopReason::MaxBytes);
                    continue;
                }
                segment
                    .add_frame(track, data, ts, packet.is_keyframe())
                    .map_err(|error| format!("libwebm add_frame failed: {error}"))?;
                written += data.len() as u64;
                counters.bytes.store(written, Ordering::Relaxed);
                counters.encoded.fetch_add(1, Ordering::Relaxed);
                counters.last_ts_ns.store(ts, Ordering::Relaxed);
            }
            Ok(())
        };

        loop {
            let wait = deadline
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(100));
            let frame = match frames.recv_timeout(wait) {
                Ok(frame) => frame,
                Err(RecvTimeoutError::Timeout) => {
                    if Instant::now() >= deadline {
                        limit = Some(StopReason::MaxDuration);
                        break;
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => break,
            };
            let begin = Instant::now();
            let mut bgra = frame.bgra;
            if config.cursor
                && let Some((x, y)) = frame.cursor
            {
                overlay_agent_cursor(&mut bgra, width, height, x, y, palette);
            }
            let converted = yuv::bgra_to_yuv420(
                &mut image,
                &bgra,
                width * 4,
                YuvRange::Limited,
                YuvStandardMatrix::Bt709,
                YuvConversionMode::Balanced,
            );
            let _ = recycle.try_send(bgra);
            if let Err(e) = converted {
                error = Some(format!("BGRA->I420 failed: {e:?}"));
                break;
            }
            timeline.push_capture(frame.ts_ns);
            let encoded = encoder.encode(
                &vpx::ImageData::I420 {
                    y: image.y_plane.borrow(),
                    u: image.u_plane.borrow(),
                    v: image.v_plane.borrow(),
                },
                &vpx::EncodeOptions {
                    force_keyframe: false,
                },
            );
            if let Err(e) = encoded {
                error = Some(format!("libvpx encode failed: {e}"));
                break;
            }
            if let Err(e) = write_packets(&mut encoder, &mut segment, &mut timeline, &mut limit) {
                error = Some(e);
                break;
            }
            counters.record_encode_time(begin.elapsed().as_nanos() as u64);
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

        if error.is_none() {
            if let Err(e) = encoder.finish() {
                error = Some(format!("libvpx finish failed: {e}"));
            } else if let Err(e) =
                write_packets(&mut encoder, &mut segment, &mut timeline, &mut limit)
            {
                error = Some(e);
            }
        }
        let reason = if error.is_some() {
            StopReason::Error
        } else {
            control.reason().unwrap_or(StopReason::Requested)
        };
        let duration_ms = timeline.duration_ms();
        let encoded = counters.encoded.load(Ordering::Relaxed);
        if encoded == 0 {
            drop(segment);
            let _ = std::fs::remove_file(&part_path);
            return Outcome {
                reason,
                duration_ms: 0,
                file_bytes: None,
                path: None,
                sha256: None,
                error: Some(error.unwrap_or_else(|| "no frame was encoded".into())),
            };
        }
        let finalized = segment
            .finalize(Some(duration_ms))
            .map_err(|_| "libwebm finalize failed".to_string())
            .and_then(|writer| {
                let mut inner = writer.into_inner();
                inner.flush().map_err(|e| e.to_string())?;
                inner
                    .into_inner()
                    .map_err(|e| e.to_string())?
                    .sync_all()
                    .map_err(|e| e.to_string())
            })
            .and_then(|()| std::fs::rename(&part_path, &final_path).map_err(|e| e.to_string()));
        if let Err(message) = finalized {
            return Outcome {
                reason: StopReason::Error,
                duration_ms,
                file_bytes: None,
                path: Some(part_path.display().to_string()),
                sha256: None,
                error: Some(error.unwrap_or(message)),
            };
        }
        let (file_bytes, sha256) = match sha256_file(&final_path) {
            Ok((bytes, hash)) => (Some(bytes), Some(hash)),
            Err(_) => (None, None),
        };
        let outcome = Outcome {
            reason,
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
                width,
                height,
                counters: &counters,
                final_path: &final_path,
            },
            &outcome,
        );
        outcome
    }

    /// `<id>.json` next to the video: configuration, counters and stop reason.
    struct Sidecar<'a> {
        recording_id: &'a str,
        space: &'a str,
        config: &'a RecordingConfig,
        width: u32,
        height: u32,
        counters: &'a RecordingCounters,
        final_path: &'a Path,
    }

    fn write_sidecar(job: &Sidecar<'_>, outcome: &Outcome) {
        let sidecar = json!({
            "id": job.recording_id,
            "space": job.space,
            "config": job.config,
            "width": job.width,
            "height": job.height,
            "durationMs": outcome.duration_ms,
            "counts": job.counters.snapshot(),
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

    fn create_private_dir(dir: &Path) -> std::io::Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)
        }
        #[cfg(not(unix))]
        {
            std::fs::create_dir_all(dir)
        }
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
