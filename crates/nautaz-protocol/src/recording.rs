//! F31 on-demand recording: pure model shared by the protocol and the CEF backend.
//!
//! Validation and limits of the `record` command, the fps pacer that decides which
//! `on_paint` frames are captured, the bounded frame queue with drop accounting and the
//! muxer timeline that turns capture timestamps into WebM block timestamps. No codec, no
//! CEF: the encoder lives in `nautaz-cef` behind the `recording` feature.

use super::*;

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};

pub const MIN_RECORD_FPS: u32 = 1;
pub const MAX_RECORD_FPS: u32 = 30;
pub const DEFAULT_RECORD_FPS: u32 = 10;
pub const MIN_RECORD_DURATION_MS: u64 = 100;
/// Wall-clock limits (spec 019, "Sesiones largas"): 30 min by default, up to 2 h.
pub const DEFAULT_RECORD_MAX_DURATION_MS: u64 = 30 * 60 * 1_000;
pub const MAX_RECORD_DURATION_MS: u64 = 2 * 60 * 60 * 1_000;
pub const MIN_RECORD_BYTES: u64 = 256 * 1024;
/// Sizes chosen so the size limit never cuts first at the worst-case target bitrate
/// (1080p, ~4.1 Mb/s): 30 min fit in 1 GiB and 2 h in 4 GiB (the MP4 `mdat` stays 32-bit).
pub const DEFAULT_RECORD_MAX_BYTES: u64 = 1024 * 1024 * 1024;
pub const MAX_RECORD_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Bytes kept free for the WebM header, cues and finalization so the file stays under
/// `maxBytes` after the last accepted block.
pub const RECORD_CONTAINER_RESERVE_BYTES: u64 = 64 * 1024;
pub const MAX_RECORD_WIDTH: u32 = 1920;
pub const MAX_RECORD_HEIGHT: u32 = 1080;
pub const MAX_CONCURRENT_RECORDINGS: usize = 2;
pub const RECORD_QUEUE_CAPACITY: usize = 4;
pub const RECORD_STOP_TIMEOUT_MS: u64 = 2_000;

const NS_PER_MS: u64 = 1_000_000;
const NS_PER_SEC: u64 = 1_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RecordCodec {
    #[default]
    Vp8,
    Vp9,
    /// Spec 019: H.264 through the user's system `ffmpeg` (MP4 only, never bundled).
    H264,
}
impl RecordCodec {
    pub const ALL: [RecordCodec; 3] = [RecordCodec::Vp8, RecordCodec::Vp9, RecordCodec::H264];
    /// Encoded in-process with the statically linked libvpx.
    pub const NATIVE: [RecordCodec; 2] = [RecordCodec::Vp8, RecordCodec::Vp9];
    pub fn parse(value: &str) -> Result<Self, CommandError> {
        match value.to_ascii_lowercase().as_str() {
            "vp8" => Ok(Self::Vp8),
            "vp9" => Ok(Self::Vp9),
            "h264" => Ok(Self::H264),
            _ => Err(CommandError::invalid_argument(format!(
                "record codec must be vp8, vp9 or h264; got {value:?}"
            ))),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Vp8 => "vp8",
            Self::Vp9 => "vp9",
            Self::H264 => "h264",
        }
    }
    pub fn is_native(self) -> bool {
        !matches!(self, Self::H264)
    }
}

/// Spec 019: output container of a recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RecordFormat {
    #[default]
    Webm,
    Mp4,
}
impl RecordFormat {
    pub const ALL: [RecordFormat; 2] = [RecordFormat::Webm, RecordFormat::Mp4];
    pub fn parse(value: &str) -> Result<Self, CommandError> {
        match value.to_ascii_lowercase().as_str() {
            "webm" => Ok(Self::Webm),
            "mp4" => Ok(Self::Mp4),
            _ => Err(CommandError::invalid_argument(format!(
                "record format must be webm or mp4; got {value:?}"
            ))),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Webm => "webm",
            Self::Mp4 => "mp4",
        }
    }
    pub fn extension(self) -> &'static str {
        self.as_str()
    }
    /// Codecs this container takes. VP8 in MP4 is not a standard mapping and H.264 in
    /// WebM is not allowed by the WebM spec.
    pub fn codecs(self) -> &'static [RecordCodec] {
        match self {
            Self::Webm => &[RecordCodec::Vp8, RecordCodec::Vp9],
            Self::Mp4 => &[RecordCodec::Vp9, RecordCodec::H264],
        }
    }
    /// Codec used when only the container is given: the native one.
    pub fn default_codec(self) -> RecordCodec {
        match self {
            Self::Webm => RecordCodec::Vp8,
            Self::Mp4 => RecordCodec::Vp9,
        }
    }
    pub fn accepts(self, codec: RecordCodec) -> bool {
        self.codecs().contains(&codec)
    }
}
impl RecordCodec {
    /// Container used when only the codec is given.
    pub fn default_format(self) -> RecordFormat {
        match self {
            Self::Vp8 | Self::Vp9 => RecordFormat::Webm,
            Self::H264 => RecordFormat::Mp4,
        }
    }
}

/// Spec 019: default container/codec of `record start` when the request omits them
/// (`artifacts setDefaults`, saved in `<config>/artifacts.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RecordDefaults {
    pub format: RecordFormat,
    pub codec: RecordCodec,
}
impl RecordDefaults {
    /// `format`/`codec` from the wire; one of them may be missing and is completed with the
    /// other's natural pair. The pair must be valid.
    pub fn from_parts(format: Option<&str>, codec: Option<&str>) -> Result<Self, CommandError> {
        let format = format.map(RecordFormat::parse).transpose()?;
        let codec = codec.map(RecordCodec::parse).transpose()?;
        let (format, codec) = match (format, codec) {
            (Some(format), Some(codec)) => (format, codec),
            (Some(format), None) => (format, format.default_codec()),
            (None, Some(codec)) => (codec.default_format(), codec),
            (None, None) => {
                return Err(CommandError::invalid_argument(
                    "recording defaults need a format, a codec or both",
                ));
            }
        };
        check_pair(format, codec)?;
        Ok(Self { format, codec })
    }
}

fn check_pair(format: RecordFormat, codec: RecordCodec) -> Result<(), CommandError> {
    if format.accepts(codec) {
        return Ok(());
    }
    let hint = match (format, codec) {
        (RecordFormat::Mp4, RecordCodec::Vp8) => {
            "VP8 in MP4 is not a standard mapping; use codec vp9 (native) or h264 (system ffmpeg)"
        }
        _ => "H.264 is only recorded into MP4",
    };
    Err(CommandError::invalid_argument(format!(
        "record format {} does not take codec {}: {hint}",
        format.as_str(),
        codec.as_str()
    ))
    .with_details(serde_json::json!({
        "format": format.as_str(),
        "codec": codec.as_str(),
        "accepted": format.codecs().iter().map(|c| c.as_str()).collect::<Vec<_>>(),
    })))
}

/// Spec 019: container and codec of one recording. Explicit values win; a missing one is
/// taken from the user's defaults when it fits the explicit one, else from the explicit
/// one's natural pair (`mp4` -> vp9, `vp8` -> webm, `h264` -> mp4). `mp4` + `vp8` and
/// `webm` + `h264` are refused with `INVALID_ARGUMENT` (never silently changed).
pub fn resolve_record_output(
    format: Option<RecordFormat>,
    codec: Option<RecordCodec>,
    defaults: RecordDefaults,
) -> Result<(RecordFormat, RecordCodec), CommandError> {
    let (format, codec) = match (format, codec) {
        (Some(format), Some(codec)) => (format, codec),
        (Some(format), None) => {
            let codec = if format.accepts(defaults.codec) {
                defaults.codec
            } else {
                format.default_codec()
            };
            (format, codec)
        }
        (None, Some(codec)) => {
            let format = if defaults.format.accepts(codec) {
                defaults.format
            } else {
                codec.default_format()
            };
            (format, codec)
        }
        (None, None) => (defaults.format, defaults.codec),
    };
    check_pair(format, codec)?;
    Ok((format, codec))
}

/// Spec 019 ("Sesiones largas"): what happens to the time the page stays still.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RecordIdle {
    /// Pauses longer than `idleThresholdMs` are cut down to a short hold (default).
    #[default]
    Skip,
    /// The video follows the wall clock, pauses included.
    Keep,
}
impl RecordIdle {
    pub fn parse(value: &str) -> Result<Self, CommandError> {
        match value.to_ascii_lowercase().as_str() {
            "skip" => Ok(Self::Skip),
            "keep" => Ok(Self::Keep),
            _ => Err(CommandError::invalid_argument(format!(
                "record idle must be skip or keep; got {value:?}"
            ))),
        }
    }
}

pub const MIN_IDLE_THRESHOLD_MS: u64 = 500;
pub const DEFAULT_IDLE_THRESHOLD_MS: u64 = 1_500;
pub const MAX_IDLE_THRESHOLD_MS: u64 = 60_000;
/// Extra recording after `record stop` so the effect of the last action is visible.
pub const DEFAULT_RECORD_TAIL_MS: u64 = 2_000;
pub const MAX_RECORD_TAIL_MS: u64 = 10_000;

/// Validated `record start` parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingConfig {
    pub fps: u32,
    pub format: RecordFormat,
    pub codec: RecordCodec,
    /// Wall-clock limit since `start` (idle time counts even when it is cut).
    pub max_duration_ms: u64,
    pub max_bytes: u64,
    /// Spec 019: the agent cursor is drawn by default (`cursor:false` hides it).
    pub cursor: bool,
    /// Spec 019: click/drag/wheel/touch marks and the key/typing caption.
    pub actions: bool,
    /// Spec 019: idle pauses are cut from the video by default.
    pub idle: RecordIdle,
    pub idle_threshold_ms: u64,
    /// Spec 019: recording continues this long after `record stop` (default 2 s).
    pub tail_ms: u64,
}
impl Default for RecordingConfig {
    fn default() -> Self {
        Self {
            fps: DEFAULT_RECORD_FPS,
            format: RecordFormat::Webm,
            codec: RecordCodec::Vp8,
            max_duration_ms: DEFAULT_RECORD_MAX_DURATION_MS,
            max_bytes: DEFAULT_RECORD_MAX_BYTES,
            cursor: true,
            actions: true,
            idle: RecordIdle::Skip,
            idle_threshold_ms: DEFAULT_IDLE_THRESHOLD_MS,
            tail_ms: DEFAULT_RECORD_TAIL_MS,
        }
    }
}
impl RecordingConfig {
    /// Whether the worker draws anything over the page.
    pub fn overlay(&self) -> bool {
        self.cursor || self.actions
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordAction {
    Start(RecordingConfig),
    /// `tail_ms` overrides the tail chosen at `start`.
    Stop {
        tail_ms: Option<u64>,
    },
    Status,
}

/// Wire parameters of `record` (all optional; start-only except `action` and `tailMs`).
#[derive(Debug, Clone, Copy, Default)]
pub struct RecordParams<'a> {
    pub fps: Option<u32>,
    pub format: Option<&'a str>,
    pub codec: Option<&'a str>,
    pub max_duration_ms: Option<u64>,
    pub max_bytes: Option<u64>,
    pub cursor: Option<bool>,
    pub actions: Option<bool>,
    pub idle: Option<&'a str>,
    pub idle_threshold_ms: Option<u64>,
    pub tail_ms: Option<u64>,
}
impl RecordParams<'_> {
    fn has_start_options(&self) -> bool {
        self.fps.is_some()
            || self.format.is_some()
            || self.codec.is_some()
            || self.max_duration_ms.is_some()
            || self.max_bytes.is_some()
            || self.cursor.is_some()
            || self.actions.is_some()
            || self.idle.is_some()
            || self.idle_threshold_ms.is_some()
    }
}

fn check_tail(tail_ms: u64) -> Result<u64, CommandError> {
    if tail_ms > MAX_RECORD_TAIL_MS {
        return Err(CommandError::invalid_argument(format!(
            "record tailMs must be 0..={MAX_RECORD_TAIL_MS}"
        )));
    }
    Ok(tail_ms)
}

/// Validate the wire parameters of `record`. Start-only options on `stop`/`status` are
/// rejected instead of being silently ignored (`stop` takes `tailMs`). `defaults`
/// completes a missing format/codec (spec 019).
pub fn parse_record_request(
    action: &str,
    params: RecordParams<'_>,
    defaults: RecordDefaults,
) -> Result<RecordAction, CommandError> {
    match action {
        "start" => {
            let builtin = RecordingConfig::default();
            let fps = params.fps.unwrap_or(builtin.fps);
            if !(MIN_RECORD_FPS..=MAX_RECORD_FPS).contains(&fps) {
                return Err(CommandError::invalid_argument(format!(
                    "record fps must be {MIN_RECORD_FPS}..={MAX_RECORD_FPS}"
                )));
            }
            let format = params.format.map(RecordFormat::parse).transpose()?;
            let codec = params.codec.map(RecordCodec::parse).transpose()?;
            let (format, codec) = resolve_record_output(format, codec, defaults)?;
            let max_duration_ms = params.max_duration_ms.unwrap_or(builtin.max_duration_ms);
            if !(MIN_RECORD_DURATION_MS..=MAX_RECORD_DURATION_MS).contains(&max_duration_ms) {
                return Err(CommandError::invalid_argument(format!(
                    "record maxDurationMs must be {MIN_RECORD_DURATION_MS}..={MAX_RECORD_DURATION_MS}"
                )));
            }
            let max_bytes = params.max_bytes.unwrap_or(builtin.max_bytes);
            if !(MIN_RECORD_BYTES..=MAX_RECORD_BYTES).contains(&max_bytes) {
                return Err(CommandError::invalid_argument(format!(
                    "record maxBytes must be {MIN_RECORD_BYTES}..={MAX_RECORD_BYTES}"
                )));
            }
            let idle = params
                .idle
                .map(RecordIdle::parse)
                .transpose()?
                .unwrap_or(builtin.idle);
            if idle == RecordIdle::Keep && params.idle_threshold_ms.is_some() {
                return Err(CommandError::invalid_argument(
                    "record idleThresholdMs only applies with idle \"skip\"",
                ));
            }
            let idle_threshold_ms = params
                .idle_threshold_ms
                .unwrap_or(builtin.idle_threshold_ms);
            if !(MIN_IDLE_THRESHOLD_MS..=MAX_IDLE_THRESHOLD_MS).contains(&idle_threshold_ms) {
                return Err(CommandError::invalid_argument(format!(
                    "record idleThresholdMs must be {MIN_IDLE_THRESHOLD_MS}..={MAX_IDLE_THRESHOLD_MS}"
                )));
            }
            let tail_ms = check_tail(params.tail_ms.unwrap_or(builtin.tail_ms))?;
            Ok(RecordAction::Start(RecordingConfig {
                fps,
                format,
                codec,
                max_duration_ms,
                max_bytes,
                cursor: params.cursor.unwrap_or(builtin.cursor),
                actions: params.actions.unwrap_or(builtin.actions),
                idle,
                idle_threshold_ms,
                tail_ms,
            }))
        }
        "stop" | "status" if params.has_start_options() => {
            Err(CommandError::invalid_argument(format!(
                "record {action} does not accept fps, format, codec, maxDurationMs, maxBytes, cursor, actions, idle or idleThresholdMs"
            )))
        }
        "status" if params.tail_ms.is_some() => Err(CommandError::invalid_argument(
            "record status does not accept tailMs",
        )),
        "stop" => Ok(RecordAction::Stop {
            tail_ms: params.tail_ms.map(check_tail).transpose()?,
        }),
        "status" => Ok(RecordAction::Status),
        _ => Err(CommandError::invalid_argument(format!(
            "record action must be start, stop or status; got {action:?}"
        ))),
    }
}

/// Encoded size for a viewport: fixed at start, even dimensions (I420), at most
/// `MAX_RECORD_WIDTH`x`MAX_RECORD_HEIGHT`. Scaling is not implemented, so a larger
/// viewport is refused.
pub fn record_dimensions(width: u32, height: u32) -> Result<(u32, u32), CommandError> {
    if width > MAX_RECORD_WIDTH || height > MAX_RECORD_HEIGHT {
        return Err(CommandError::new(
            "RECORDING_RESOLUTION",
            format!(
                "viewport {width}x{height} exceeds the {MAX_RECORD_WIDTH}x{MAX_RECORD_HEIGHT} recording limit; resize the space first"
            ),
        ));
    }
    let (width, height) = (width & !1, height & !1);
    if width < 2 || height < 2 {
        return Err(CommandError::invalid_argument(
            "record needs a viewport of at least 2x2",
        ));
    }
    Ok((width, height))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaceDecision {
    /// Capture this paint with its timestamp relative to the recording start.
    Capture { ts_ns: u64 },
    /// Same fps slot as the previous capture.
    SkipFps,
    /// `maxDurationMs` reached: stop the recording.
    Expired,
}

/// fps filter for damage-driven paints. Time is split into slots of `1/fps`; a paint is
/// captured when it falls in a slot later than the last captured one (rounded to the
/// nearest slot so 60 Hz paints keep the requested 30 fps). Never more than one frame per
/// slot, never a burst to catch up: static pages simply produce no frames (VFR).
#[derive(Debug, Clone)]
pub struct FramePacer {
    period_ns: u64,
    max_duration_ns: u64,
    last_slot: Option<u64>,
}
impl FramePacer {
    pub fn new(fps: u32, max_duration_ms: u64) -> Self {
        Self {
            period_ns: NS_PER_SEC / u64::from(fps.max(1)),
            max_duration_ns: max_duration_ms.saturating_mul(NS_PER_MS),
            last_slot: None,
        }
    }
    pub fn period_ns(&self) -> u64 {
        self.period_ns
    }
    pub fn admit(&mut self, elapsed_ns: u64) -> PaceDecision {
        if elapsed_ns >= self.max_duration_ns {
            return PaceDecision::Expired;
        }
        let slot = (elapsed_ns + self.period_ns / 2) / self.period_ns;
        if self.last_slot.is_some_and(|last| slot <= last) {
            return PaceDecision::SkipFps;
        }
        self.last_slot = Some(slot);
        PaceDecision::Capture { ts_ns: elapsed_ns }
    }
}

/// Live counters shared by the producer (`on_paint`, CEF UI thread) and the encoder
/// worker. `captured` = frames admitted by the fps filter; each one ends as `encoded`,
/// `droppedQueue` (queue full) or `droppedLimit` (arrived after a limit stopped writing).
/// Spec 019: `synthesized` frames repeat the last paint while the overlay animates and
/// are encoded too: `captured + synthesized = encoded + droppedQueue + droppedLimit`.
#[derive(Debug, Default)]
pub struct RecordingCounters {
    pub captured: AtomicU64,
    pub skipped_by_fps: AtomicU64,
    pub dropped_queue: AtomicU64,
    pub dropped_limit: AtomicU64,
    pub encoded: AtomicU64,
    pub synthesized: AtomicU64,
    /// Spec 019: wall time cut from the video, pauses cut and quiet frames not encoded.
    pub idle_skipped_ns: AtomicU64,
    pub idle_skips: AtomicU64,
    pub idle_dropped: AtomicU64,
    pub bytes: AtomicU64,
    pub last_ts_ns: AtomicU64,
    pub encode_ns_total: AtomicU64,
    pub encode_ns_max: AtomicU64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RecordingCounts {
    pub captured: u64,
    pub skipped_by_fps: u64,
    pub dropped_queue: u64,
    pub dropped_limit: u64,
    pub encoded: u64,
    /// Spec 019: frames repeated from the last paint so the overlay animation is visible.
    pub synthesized: u64,
    /// Spec 019: wall time cut from the video by idle skipping, in ms.
    pub idle_skipped_ms: u64,
    /// Number of pauses cut.
    pub idle_skips: u64,
    /// Frames without a visible change that fell inside a cut pause (not encoded).
    pub idle_dropped: u64,
    pub bytes: u64,
    /// Mean BGRA->I420 + encode + mux time per encoded frame, in microseconds.
    pub encode_avg_us: u64,
    pub encode_max_us: u64,
}
impl RecordingCounters {
    pub fn snapshot(&self) -> RecordingCounts {
        let encoded = self.encoded.load(Ordering::Relaxed);
        let total = self.encode_ns_total.load(Ordering::Relaxed);
        RecordingCounts {
            captured: self.captured.load(Ordering::Relaxed),
            skipped_by_fps: self.skipped_by_fps.load(Ordering::Relaxed),
            dropped_queue: self.dropped_queue.load(Ordering::Relaxed),
            dropped_limit: self.dropped_limit.load(Ordering::Relaxed),
            encoded,
            synthesized: self.synthesized.load(Ordering::Relaxed),
            idle_skipped_ms: self.idle_skipped_ns.load(Ordering::Relaxed) / NS_PER_MS,
            idle_skips: self.idle_skips.load(Ordering::Relaxed),
            idle_dropped: self.idle_dropped.load(Ordering::Relaxed),
            bytes: self.bytes.load(Ordering::Relaxed),
            encode_avg_us: total.checked_div(encoded).unwrap_or(0) / 1_000,
            encode_max_us: self.encode_ns_max.load(Ordering::Relaxed) / 1_000,
        }
    }
    pub fn record_encode_time(&self, ns: u64) {
        self.encode_ns_total.fetch_add(ns, Ordering::Relaxed);
        self.encode_ns_max.fetch_max(ns, Ordering::Relaxed);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    Queued,
    Dropped,
    Closed,
}

/// Producer side of the bounded frame queue. `offer` never blocks: a full queue drops the
/// frame and counts it, so the CEF UI thread is never stalled by the encoder.
pub struct FrameSender<T> {
    tx: SyncSender<T>,
    counters: Arc<RecordingCounters>,
}
impl<T> FrameSender<T> {
    pub fn offer(&self, item: T) -> Offer {
        self.counters.captured.fetch_add(1, Ordering::Relaxed);
        match self.tx.try_send(item) {
            Ok(()) => Offer::Queued,
            Err(TrySendError::Full(_)) => {
                self.counters.dropped_queue.fetch_add(1, Ordering::Relaxed);
                Offer::Dropped
            }
            Err(TrySendError::Disconnected(_)) => {
                self.counters.dropped_limit.fetch_add(1, Ordering::Relaxed);
                Offer::Closed
            }
        }
    }
    pub fn counters(&self) -> &Arc<RecordingCounters> {
        &self.counters
    }
}

pub fn frame_queue<T>(
    capacity: usize,
    counters: Arc<RecordingCounters>,
) -> (FrameSender<T>, Receiver<T>) {
    let (tx, rx) = sync_channel(capacity.max(1));
    (FrameSender { tx, counters }, rx)
}

/// Maps encoder packets to WebM block timestamps. The libvpx wrapper uses a frame
/// counter as pts, so the real capture timestamps are kept in a FIFO and each packet
/// takes the next one. Blocks are strictly increasing in milliseconds (the WebM
/// TimecodeScale) and the declared duration is the last block plus one fps period.
#[derive(Debug, Clone)]
pub struct MuxTimeline {
    pending: VecDeque<u64>,
    last_ms: Option<u64>,
    period_ms: u64,
}
impl MuxTimeline {
    pub fn new(fps: u32) -> Self {
        Self {
            pending: VecDeque::new(),
            last_ms: None,
            period_ms: (1_000 / u64::from(fps.max(1))).max(1),
        }
    }
    pub fn push_capture(&mut self, ts_ns: u64) {
        self.pending.push_back(ts_ns);
    }
    /// Timestamp in nanoseconds (whole milliseconds) for the next encoded packet.
    pub fn next_packet_ns(&mut self) -> u64 {
        let wanted = self
            .pending
            .pop_front()
            .map(|ts| ts / NS_PER_MS)
            .or(self.last_ms)
            .unwrap_or(0);
        let ms = match self.last_ms {
            Some(last) => wanted.max(last + 1),
            None => wanted,
        };
        self.last_ms = Some(ms);
        ms * NS_PER_MS
    }
    /// Duration to declare in the segment, in milliseconds.
    pub fn duration_ms(&self) -> u64 {
        self.last_ms.map_or(0, |last| last + self.period_ms)
    }
}

/// `true` when writing `packet` keeps the file within `max_bytes`, leaving
/// `RECORD_CONTAINER_RESERVE_BYTES` for headers, cues and finalization.
pub fn quota_allows(written: u64, packet: u64, max_bytes: u64) -> bool {
    written.saturating_add(packet) <= max_bytes.saturating_sub(RECORD_CONTAINER_RESERVE_BYTES)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StopReason {
    Requested,
    MaxDuration,
    MaxBytes,
    SpaceClosed,
    Shutdown,
    /// The space's renderer process terminated; the file is finalized with what arrived.
    RendererCrashed,
    Error,
}

/// `status.recording` and `record status`/`stop` payload.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingStatus {
    pub id: String,
    /// `recording`, `stopping` or `stopped`.
    pub state: String,
    pub format: RecordFormat,
    pub codec: RecordCodec,
    /// Spec 019: the ffmpeg encoder of an H.264 recording (`libx264`, ...); `null` = libvpx.
    pub encoder: Option<String>,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub cursor: bool,
    pub actions: bool,
    pub max_duration_ms: u64,
    pub max_bytes: u64,
    /// Spec 019: `skip` (default) or `keep`, the threshold and the tail after `stop`.
    pub idle: RecordIdle,
    pub idle_threshold_ms: u64,
    pub tail_ms: u64,
    pub started_at: u64,
    /// Wall-clock time since `start` (frozen at the end once stopped).
    pub elapsed_ms: u64,
    /// Declared video duration (last block + one period); `0` until stopped. With idle
    /// skipping it is shorter than `elapsedMs` by about `idleSkippedMs`.
    pub duration_ms: u64,
    #[serde(flatten)]
    pub counts: RecordingCounts,
    pub stop_reason: Option<StopReason>,
    pub path: Option<String>,
    pub sha256: Option<String>,
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(action: &str, params: RecordParams<'_>) -> Result<RecordAction, CommandError> {
        parse_record_request(action, params, RecordDefaults::default())
    }
    fn start(params: RecordParams<'_>) -> Result<RecordingConfig, CommandError> {
        match parse("start", params)? {
            RecordAction::Start(config) => Ok(config),
            other => panic!("start expected, got {other:?}"),
        }
    }

    #[test]
    fn start_defaults_and_bounds() {
        let config = start(RecordParams::default()).unwrap();
        assert_eq!(config, RecordingConfig::default());
        assert_eq!(config.codec, RecordCodec::Vp8);
        assert_eq!(config.format, RecordFormat::Webm);
        assert_eq!(config.fps, 10);
        // Spec 019: the cursor and the action marks are on by default in recordings.
        assert!(config.cursor && config.actions && config.overlay());
        for fps in [0, 31] {
            let error = start(RecordParams {
                fps: Some(fps),
                ..Default::default()
            });
            assert_eq!(error.unwrap_err().code, "INVALID_ARGUMENT");
        }
        for fps in [1, 30] {
            assert!(
                start(RecordParams {
                    fps: Some(fps),
                    ..Default::default()
                })
                .is_ok()
            );
        }
        assert!(
            start(RecordParams {
                codec: Some("vp9"),
                ..Default::default()
            })
            .is_ok()
        );
        assert!(
            start(RecordParams {
                codec: Some("av1"),
                ..Default::default()
            })
            .is_err()
        );
        for duration in [MIN_RECORD_DURATION_MS - 1, MAX_RECORD_DURATION_MS + 1] {
            let params = RecordParams {
                max_duration_ms: Some(duration),
                ..Default::default()
            };
            assert!(start(params).is_err());
        }
        for bytes in [MIN_RECORD_BYTES - 1, MAX_RECORD_BYTES + 1] {
            let params = RecordParams {
                max_bytes: Some(bytes),
                ..Default::default()
            };
            assert!(start(params).is_err());
        }
        let off = start(RecordParams {
            cursor: Some(false),
            actions: Some(false),
            ..Default::default()
        })
        .unwrap();
        assert!(!off.cursor && !off.actions && !off.overlay());
    }

    #[test]
    fn s019_format_and_codec_pairs() {
        let pair = |format: Option<&str>, codec: Option<&str>| {
            start(RecordParams {
                format,
                codec,
                ..Default::default()
            })
            .map(|config| (config.format, config.codec))
        };
        use RecordCodec::*;
        use RecordFormat::*;
        assert_eq!(pair(Some("mp4"), None).unwrap(), (Mp4, Vp9));
        assert_eq!(pair(Some("MP4"), Some("vp9")).unwrap(), (Mp4, Vp9));
        assert_eq!(pair(Some("mp4"), Some("h264")).unwrap(), (Mp4, H264));
        assert_eq!(pair(None, Some("h264")).unwrap(), (Mp4, H264));
        assert_eq!(pair(None, Some("vp9")).unwrap(), (Webm, Vp9));
        assert_eq!(pair(Some("webm"), None).unwrap(), (Webm, Vp8));
        let vp8_mp4 = pair(Some("mp4"), Some("vp8")).unwrap_err();
        assert_eq!(vp8_mp4.code, "INVALID_ARGUMENT");
        assert!(
            vp8_mp4.message.contains("VP8 in MP4"),
            "{}",
            vp8_mp4.message
        );
        assert_eq!(
            vp8_mp4.details.unwrap()["accepted"],
            serde_json::json!(["vp9", "h264"])
        );
        assert_eq!(
            pair(Some("webm"), Some("h264")).unwrap_err().code,
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            pair(Some("mkv"), None).unwrap_err().code,
            "INVALID_ARGUMENT"
        );
    }

    #[test]
    fn s019_saved_defaults_fill_only_what_is_missing() {
        let mp4_h264 = RecordDefaults {
            format: RecordFormat::Mp4,
            codec: RecordCodec::H264,
        };
        let resolve = |format, codec| resolve_record_output(format, codec, mp4_h264).unwrap();
        use RecordCodec::*;
        use RecordFormat::*;
        assert_eq!(resolve(None, None), (Mp4, H264));
        // The saved codec fits mp4; an explicit webm takes its own native codec.
        assert_eq!(resolve(Some(Mp4), None), (Mp4, H264));
        assert_eq!(resolve(Some(Webm), None), (Webm, Vp8));
        // The saved mp4 takes vp9; vp8 falls back to its natural container.
        assert_eq!(resolve(None, Some(Vp9)), (Mp4, Vp9));
        assert_eq!(resolve(None, Some(Vp8)), (Webm, Vp8));
        assert!(resolve_record_output(Some(Mp4), Some(Vp8), mp4_h264).is_err());
        // Saved pairs are validated the same way.
        assert_eq!(
            RecordDefaults::from_parts(Some("mp4"), None).unwrap(),
            RecordDefaults {
                format: Mp4,
                codec: Vp9
            }
        );
        assert_eq!(
            RecordDefaults::from_parts(None, Some("h264")).unwrap(),
            mp4_h264
        );
        assert!(RecordDefaults::from_parts(Some("mp4"), Some("vp8")).is_err());
        assert!(RecordDefaults::from_parts(None, None).is_err());
        let wire = serde_json::to_value(mp4_h264).unwrap();
        assert_eq!(wire, serde_json::json!({"format": "mp4", "codec": "h264"}));
    }

    #[test]
    fn stop_and_status_reject_start_options() {
        assert_eq!(
            parse("stop", RecordParams::default()).unwrap(),
            RecordAction::Stop { tail_ms: None }
        );
        assert_eq!(
            parse("status", RecordParams::default()).unwrap(),
            RecordAction::Status
        );
        assert!(
            parse(
                "stop",
                RecordParams {
                    fps: Some(10),
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert!(
            parse(
                "status",
                RecordParams {
                    cursor: Some(true),
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert!(
            parse(
                "stop",
                RecordParams {
                    format: Some("mp4"),
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert!(
            parse(
                "stop",
                RecordParams {
                    actions: Some(true),
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert!(parse("pause", RecordParams::default()).is_err());
    }

    #[test]
    fn record_wire_command_validates_and_is_lease_gated() {
        let parse = |json: &str| -> Request { serde_json::from_str(json).unwrap() };
        for json in [
            r#"{"id":"1","method":"record","params":{"space":"s","action":"start"}}"#,
            r#"{"id":"1","method":"record","params":{"space":"s","action":"start","fps":30,"codec":"vp9","maxDurationMs":5000,"maxBytes":1048576,"cursor":true,"lease":"t"}}"#,
            r#"{"id":"1","method":"record","params":{"space":"s","action":"start","format":"mp4","actions":false}}"#,
            r#"{"id":"1","method":"record","params":{"space":"s","action":"start","format":"mp4","codec":"h264"}}"#,
            r#"{"id":"1","method":"record","params":{"space":"s","action":"stop"}}"#,
            r#"{"id":"1","method":"record","params":{"space":"s","action":"status"}}"#,
        ] {
            let request = parse(json);
            request
                .command
                .validate()
                .unwrap_or_else(|e| panic!("{json}: {e:?}"));
            assert!(request.command.requires_lease(), "{json}");
        }
        let with_lease = parse(
            r#"{"id":"1","method":"record","params":{"space":"s","action":"stop","lease":"tok"}}"#,
        );
        assert_eq!(with_lease.command.lease_token(), Some("tok"));
        for json in [
            r#"{"id":"1","method":"record","params":{"space":"s","action":"start","fps":0}}"#,
            r#"{"id":"1","method":"record","params":{"space":"s","action":"start","codec":"av1"}}"#,
            r#"{"id":"1","method":"record","params":{"space":"s","action":"start","maxBytes":1}}"#,
            r#"{"id":"1","method":"record","params":{"space":"s","action":"stop","fps":10}}"#,
            r#"{"id":"1","method":"record","params":{"space":"s","action":"start","format":"mp4","codec":"vp8"}}"#,
            r#"{"id":"1","method":"record","params":{"space":"s","action":"start","format":"avi"}}"#,
        ] {
            assert_eq!(
                parse(json).command.validate().unwrap_err().code,
                "INVALID_ARGUMENT",
                "{json}"
            );
        }
        assert!(
            serde_json::from_str::<Request>(
                r#"{"id":"1","method":"record","params":{"space":"s","action":"start","audio":true}}"#
            )
            .is_err()
        );
    }

    #[test]
    fn dimensions_are_even_and_capped() {
        assert_eq!(record_dimensions(1280, 800).unwrap(), (1280, 800));
        assert_eq!(record_dimensions(1279, 799).unwrap(), (1278, 798));
        assert_eq!(record_dimensions(1920, 1080).unwrap(), (1920, 1080));
        assert_eq!(
            record_dimensions(1921, 800).unwrap_err().code,
            "RECORDING_RESOLUTION"
        );
        assert_eq!(
            record_dimensions(1280, 1081).unwrap_err().code,
            "RECORDING_RESOLUTION"
        );
    }

    #[test]
    fn pacer_keeps_one_frame_per_slot_at_60hz_paints() {
        let mut pacer = FramePacer::new(30, 60_000);
        let mut captured = Vec::new();
        // 60 Hz paints for one second, with a little jitter.
        for n in 0..60u64 {
            let ts = n * 16_666_667 + (n % 3) * 200_000;
            if let PaceDecision::Capture { ts_ns } = pacer.admit(ts) {
                captured.push(ts_ns);
            }
        }
        assert!((29..=31).contains(&captured.len()), "{}", captured.len());
        assert!(captured.windows(2).all(|w| w[1] > w[0]));
        assert_eq!(captured[0], 0);
    }

    #[test]
    fn pacer_skips_within_slot_and_never_bursts() {
        let mut pacer = FramePacer::new(10, 60_000);
        assert_eq!(pacer.admit(0), PaceDecision::Capture { ts_ns: 0 });
        assert_eq!(pacer.admit(20_000_000), PaceDecision::SkipFps);
        // A paint after a 2 s static gap is one frame with its real timestamp.
        assert_eq!(
            pacer.admit(2_000_000_000),
            PaceDecision::Capture {
                ts_ns: 2_000_000_000
            }
        );
        assert_eq!(pacer.admit(2_010_000_000), PaceDecision::SkipFps);
        assert_eq!(
            pacer.admit(2_100_000_000),
            PaceDecision::Capture {
                ts_ns: 2_100_000_000
            }
        );
    }

    #[test]
    fn pacer_expires_at_max_duration() {
        let mut pacer = FramePacer::new(30, 1_000);
        assert!(matches!(
            pacer.admit(999_000_000),
            PaceDecision::Capture { .. }
        ));
        assert_eq!(pacer.admit(1_000_000_000), PaceDecision::Expired);
    }

    #[test]
    fn queue_drops_when_full_and_counts() {
        let counters = Arc::new(RecordingCounters::default());
        let (tx, rx) = frame_queue::<u32>(2, counters.clone());
        assert_eq!(tx.offer(1), Offer::Queued);
        assert_eq!(tx.offer(2), Offer::Queued);
        assert_eq!(tx.offer(3), Offer::Dropped);
        assert_eq!(rx.recv().unwrap(), 1);
        assert_eq!(tx.offer(4), Offer::Queued);
        drop(rx);
        assert_eq!(tx.offer(5), Offer::Closed);
        let counts = counters.snapshot();
        assert_eq!(counts.captured, 5);
        assert_eq!(counts.dropped_queue, 1);
        assert_eq!(counts.dropped_limit, 1);
    }

    #[test]
    fn encode_time_accounting() {
        let counters = RecordingCounters::default();
        counters.encoded.store(2, Ordering::Relaxed);
        counters.record_encode_time(10_000_000);
        counters.record_encode_time(20_000_000);
        let counts = counters.snapshot();
        assert_eq!(counts.encode_avg_us, 15_000);
        assert_eq!(counts.encode_max_us, 20_000);
    }

    #[test]
    fn timeline_uses_real_timestamps_strictly_increasing() {
        let mut timeline = MuxTimeline::new(10);
        assert_eq!(timeline.duration_ms(), 0);
        timeline.push_capture(0);
        timeline.push_capture(1_500_000_000);
        timeline.push_capture(1_500_400_000); // same millisecond as the previous one
        assert_eq!(timeline.next_packet_ns(), 0);
        assert_eq!(timeline.next_packet_ns(), 1_500_000_000);
        assert_eq!(timeline.next_packet_ns(), 1_501_000_000);
        // A packet without a pending capture (encoder flush) still moves forward.
        assert_eq!(timeline.next_packet_ns(), 1_502_000_000);
        assert_eq!(timeline.duration_ms(), 1_602);
    }

    #[test]
    fn quota_keeps_container_reserve() {
        let max = 1_000_000;
        let budget = max - RECORD_CONTAINER_RESERVE_BYTES;
        assert!(quota_allows(0, budget, max));
        assert!(!quota_allows(1, budget, max));
        assert!(!quota_allows(0, 1, RECORD_CONTAINER_RESERVE_BYTES));
        assert!(!quota_allows(u64::MAX, 1, max));
    }

    #[test]
    fn status_serializes_flat_counts() {
        let status = RecordingStatus {
            id: "r".into(),
            state: "stopped".into(),
            format: RecordFormat::Webm,
            codec: RecordCodec::Vp8,
            encoder: None,
            fps: 10,
            width: 1280,
            height: 800,
            cursor: false,
            actions: true,
            max_duration_ms: 60_000,
            max_bytes: DEFAULT_RECORD_MAX_BYTES,
            idle: RecordIdle::Skip,
            idle_threshold_ms: DEFAULT_IDLE_THRESHOLD_MS,
            tail_ms: DEFAULT_RECORD_TAIL_MS,
            started_at: 1,
            elapsed_ms: 2,
            duration_ms: 3,
            counts: RecordingCounts {
                encoded: 4,
                dropped_queue: 1,
                ..Default::default()
            },
            stop_reason: Some(StopReason::MaxBytes),
            path: None,
            sha256: None,
            error: None,
        };
        let value = serde_json::to_value(&status).unwrap();
        assert_eq!(value["codec"], "vp8");
        assert_eq!(value["encoded"], 4);
        assert_eq!(value["droppedQueue"], 1);
        assert_eq!(value["stopReason"], "maxBytes");
    }

    #[test]
    fn long_sessions_limits_and_defaults() {
        // 30 min by default, up to 2 h; the default size never cuts a default-length
        // recording at the worst-case target bitrate (1080p, ~4.1 Mb/s).
        assert_eq!(DEFAULT_RECORD_MAX_DURATION_MS, 30 * 60 * 1_000);
        assert_eq!(MAX_RECORD_DURATION_MS, 2 * 60 * 60 * 1_000);
        assert_eq!(DEFAULT_RECORD_MAX_BYTES, 1024 * 1024 * 1024);
        assert_eq!(MAX_RECORD_BYTES, 4 * 1024 * 1024 * 1024);
        let worst_bits_per_sec = 1920u64 * 1080 * 2;
        let at_default = worst_bits_per_sec * DEFAULT_RECORD_MAX_DURATION_MS / 1_000 / 8;
        assert!(at_default < DEFAULT_RECORD_MAX_BYTES, "{at_default}");
        let at_max = worst_bits_per_sec * MAX_RECORD_DURATION_MS / 1_000 / 8;
        assert!(at_max < MAX_RECORD_BYTES, "{at_max}");
        for duration in [600_001, 3_600_000, MAX_RECORD_DURATION_MS] {
            let config = start(RecordParams {
                max_duration_ms: Some(duration),
                ..Default::default()
            })
            .unwrap();
            assert_eq!(config.max_duration_ms, duration);
        }
        assert!(
            start(RecordParams {
                max_bytes: Some(3 * 1024 * 1024 * 1024),
                ..Default::default()
            })
            .is_ok()
        );
    }

    #[test]
    fn idle_and_tail_params() {
        let config = start(RecordParams::default()).unwrap();
        assert_eq!(config.idle, RecordIdle::Skip);
        assert_eq!(config.idle_threshold_ms, DEFAULT_IDLE_THRESHOLD_MS);
        assert_eq!(config.tail_ms, DEFAULT_RECORD_TAIL_MS);
        let keep = start(RecordParams {
            idle: Some("keep"),
            tail_ms: Some(0),
            ..Default::default()
        })
        .unwrap();
        assert_eq!((keep.idle, keep.tail_ms), (RecordIdle::Keep, 0));
        let tuned = start(RecordParams {
            idle: Some("skip"),
            idle_threshold_ms: Some(5_000),
            tail_ms: Some(MAX_RECORD_TAIL_MS),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(tuned.idle_threshold_ms, 5_000);
        let bad = |params: RecordParams<'_>| start(params).unwrap_err().code;
        assert_eq!(
            bad(RecordParams {
                idle: Some("pause"),
                ..Default::default()
            }),
            "INVALID_ARGUMENT"
        );
        for threshold in [MIN_IDLE_THRESHOLD_MS - 1, MAX_IDLE_THRESHOLD_MS + 1] {
            assert_eq!(
                bad(RecordParams {
                    idle_threshold_ms: Some(threshold),
                    ..Default::default()
                }),
                "INVALID_ARGUMENT"
            );
        }
        // A threshold only means something when idle time is skipped.
        assert_eq!(
            bad(RecordParams {
                idle: Some("keep"),
                idle_threshold_ms: Some(2_000),
                ..Default::default()
            }),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            bad(RecordParams {
                tail_ms: Some(MAX_RECORD_TAIL_MS + 1),
                ..Default::default()
            }),
            "INVALID_ARGUMENT"
        );
        // `stop` may override the tail; every other start option is still refused there.
        assert_eq!(
            parse(
                "stop",
                RecordParams {
                    tail_ms: Some(500),
                    ..Default::default()
                }
            )
            .unwrap(),
            RecordAction::Stop { tail_ms: Some(500) }
        );
        assert!(
            parse(
                "stop",
                RecordParams {
                    tail_ms: Some(MAX_RECORD_TAIL_MS + 1),
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert!(
            parse(
                "stop",
                RecordParams {
                    idle: Some("keep"),
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert!(
            parse(
                "status",
                RecordParams {
                    tail_ms: Some(0),
                    ..Default::default()
                }
            )
            .is_err()
        );
        for json in [
            r#"{"id":"1","method":"record","params":{"space":"s","action":"start","idle":"keep","tailMs":0,"maxDurationMs":7200000,"maxBytes":4294967296}}"#,
            r#"{"id":"1","method":"record","params":{"space":"s","action":"start","idleThresholdMs":3000}}"#,
            r#"{"id":"1","method":"record","params":{"space":"s","action":"stop","tailMs":0}}"#,
        ] {
            let wire: Request = serde_json::from_str(json).unwrap();
            wire.command
                .validate()
                .unwrap_or_else(|e| panic!("{json}: {e:?}"));
        }
    }

    #[test]
    fn status_reports_idle_and_tail() {
        let counts = RecordingCounts {
            idle_skipped_ms: 4_200,
            idle_skips: 2,
            idle_dropped: 3,
            ..Default::default()
        };
        let value = serde_json::to_value(counts).unwrap();
        assert_eq!(value["idleSkippedMs"], 4_200);
        assert_eq!(value["idleSkips"], 2);
        assert_eq!(value["idleDropped"], 3);
        assert_eq!(serde_json::to_value(RecordIdle::Skip).unwrap(), "skip");
    }

    #[test]
    fn renderer_crash_is_a_distinct_stop_reason() {
        let value = serde_json::to_value(StopReason::RendererCrashed).unwrap();
        assert_eq!(value, "rendererCrashed");
    }
}
