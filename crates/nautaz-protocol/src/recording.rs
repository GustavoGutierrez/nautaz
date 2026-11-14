//! F31 on-demand recording: pure model shared by the protocol and the CEF backend.
//!
//! Validation and limits of the `record` command, the fps pacer that decides which
//! `on_paint` frames are captured, the bounded frame queue with drop accounting and the
//! muxer timeline that turns capture timestamps into WebM block timestamps. No codec, no
//! CEF: the encoder lives in `nautaz-cef` behind the `recording` feature.

use super::*;

use serde::Serialize;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};

pub const MIN_RECORD_FPS: u32 = 1;
pub const MAX_RECORD_FPS: u32 = 30;
pub const DEFAULT_RECORD_FPS: u32 = 10;
pub const MIN_RECORD_DURATION_MS: u64 = 100;
pub const DEFAULT_RECORD_MAX_DURATION_MS: u64 = 60_000;
pub const MAX_RECORD_DURATION_MS: u64 = 600_000;
pub const MIN_RECORD_BYTES: u64 = 256 * 1024;
pub const DEFAULT_RECORD_MAX_BYTES: u64 = 200 * 1024 * 1024;
pub const MAX_RECORD_BYTES: u64 = 2 * 1024 * 1024 * 1024;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RecordCodec {
    #[default]
    Vp8,
    Vp9,
}
impl RecordCodec {
    pub const ALL: [RecordCodec; 2] = [RecordCodec::Vp8, RecordCodec::Vp9];
    pub fn parse(value: &str) -> Result<Self, CommandError> {
        match value.to_ascii_lowercase().as_str() {
            "vp8" => Ok(Self::Vp8),
            "vp9" => Ok(Self::Vp9),
            _ => Err(CommandError::invalid_argument(format!(
                "record codec must be vp8 or vp9; got {value:?}"
            ))),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Vp8 => "vp8",
            Self::Vp9 => "vp9",
        }
    }
}

/// Validated `record start` parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingConfig {
    pub fps: u32,
    pub codec: RecordCodec,
    pub max_duration_ms: u64,
    pub max_bytes: u64,
    pub cursor: bool,
}
impl Default for RecordingConfig {
    fn default() -> Self {
        Self {
            fps: DEFAULT_RECORD_FPS,
            codec: RecordCodec::Vp8,
            max_duration_ms: DEFAULT_RECORD_MAX_DURATION_MS,
            max_bytes: DEFAULT_RECORD_MAX_BYTES,
            cursor: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordAction {
    Start(RecordingConfig),
    Stop,
    Status,
}

/// Validate the wire parameters of `record`. Start-only options on `stop`/`status` are
/// rejected instead of being silently ignored.
pub fn parse_record_request(
    action: &str,
    fps: Option<u32>,
    codec: Option<&str>,
    max_duration_ms: Option<u64>,
    max_bytes: Option<u64>,
    cursor: Option<bool>,
) -> Result<RecordAction, CommandError> {
    let has_start_options = fps.is_some()
        || codec.is_some()
        || max_duration_ms.is_some()
        || max_bytes.is_some()
        || cursor.is_some();
    match action {
        "start" => {
            let defaults = RecordingConfig::default();
            let fps = fps.unwrap_or(defaults.fps);
            if !(MIN_RECORD_FPS..=MAX_RECORD_FPS).contains(&fps) {
                return Err(CommandError::invalid_argument(format!(
                    "record fps must be {MIN_RECORD_FPS}..={MAX_RECORD_FPS}"
                )));
            }
            let codec = codec
                .map(RecordCodec::parse)
                .transpose()?
                .unwrap_or_default();
            let max_duration_ms = max_duration_ms.unwrap_or(defaults.max_duration_ms);
            if !(MIN_RECORD_DURATION_MS..=MAX_RECORD_DURATION_MS).contains(&max_duration_ms) {
                return Err(CommandError::invalid_argument(format!(
                    "record maxDurationMs must be {MIN_RECORD_DURATION_MS}..={MAX_RECORD_DURATION_MS}"
                )));
            }
            let max_bytes = max_bytes.unwrap_or(defaults.max_bytes);
            if !(MIN_RECORD_BYTES..=MAX_RECORD_BYTES).contains(&max_bytes) {
                return Err(CommandError::invalid_argument(format!(
                    "record maxBytes must be {MIN_RECORD_BYTES}..={MAX_RECORD_BYTES}"
                )));
            }
            Ok(RecordAction::Start(RecordingConfig {
                fps,
                codec,
                max_duration_ms,
                max_bytes,
                cursor: cursor.unwrap_or(false),
            }))
        }
        "stop" | "status" if has_start_options => Err(CommandError::invalid_argument(format!(
            "record {action} does not accept fps, codec, maxDurationMs, maxBytes or cursor"
        ))),
        "stop" => Ok(RecordAction::Stop),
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
#[derive(Debug, Default)]
pub struct RecordingCounters {
    pub captured: AtomicU64,
    pub skipped_by_fps: AtomicU64,
    pub dropped_queue: AtomicU64,
    pub dropped_limit: AtomicU64,
    pub encoded: AtomicU64,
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
            bytes: self.bytes.load(Ordering::Relaxed),
            encode_avg_us: if encoded == 0 {
                0
            } else {
                total / encoded / 1_000
            },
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
    pub codec: RecordCodec,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub cursor: bool,
    pub max_duration_ms: u64,
    pub max_bytes: u64,
    pub started_at: u64,
    pub elapsed_ms: u64,
    /// Declared WebM duration (last block + one period); `0` until stopped.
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

    #[test]
    fn start_defaults_and_bounds() {
        let RecordAction::Start(config) =
            parse_record_request("start", None, None, None, None, None).unwrap()
        else {
            panic!("start expected");
        };
        assert_eq!(config, RecordingConfig::default());
        assert_eq!(config.codec, RecordCodec::Vp8);
        assert_eq!(config.fps, 10);
        for fps in [0, 31] {
            let error = parse_record_request("start", Some(fps), None, None, None, None);
            assert_eq!(error.unwrap_err().code, "INVALID_ARGUMENT");
        }
        for fps in [1, 30] {
            assert!(parse_record_request("start", Some(fps), None, None, None, None).is_ok());
        }
        assert!(parse_record_request("start", None, Some("vp9"), None, None, None).is_ok());
        assert!(parse_record_request("start", None, Some("h264"), None, None, None).is_err());
        for duration in [MIN_RECORD_DURATION_MS - 1, MAX_RECORD_DURATION_MS + 1] {
            assert!(parse_record_request("start", None, None, Some(duration), None, None).is_err());
        }
        for bytes in [MIN_RECORD_BYTES - 1, MAX_RECORD_BYTES + 1] {
            assert!(parse_record_request("start", None, None, None, Some(bytes), None).is_err());
        }
    }

    #[test]
    fn stop_and_status_reject_start_options() {
        assert_eq!(
            parse_record_request("stop", None, None, None, None, None).unwrap(),
            RecordAction::Stop
        );
        assert_eq!(
            parse_record_request("status", None, None, None, None, None).unwrap(),
            RecordAction::Status
        );
        assert!(parse_record_request("stop", Some(10), None, None, None, None).is_err());
        assert!(parse_record_request("status", None, None, None, None, Some(true)).is_err());
        assert!(parse_record_request("pause", None, None, None, None, None).is_err());
    }

    #[test]
    fn record_wire_command_validates_and_is_lease_gated() {
        let parse = |json: &str| -> Request { serde_json::from_str(json).unwrap() };
        for json in [
            r#"{"id":"1","method":"record","params":{"space":"s","action":"start"}}"#,
            r#"{"id":"1","method":"record","params":{"space":"s","action":"start","fps":30,"codec":"vp9","maxDurationMs":5000,"maxBytes":1048576,"cursor":true,"lease":"t"}}"#,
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
            codec: RecordCodec::Vp8,
            fps: 10,
            width: 1280,
            height: 800,
            cursor: false,
            max_duration_ms: 60_000,
            max_bytes: DEFAULT_RECORD_MAX_BYTES,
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
    fn renderer_crash_is_a_distinct_stop_reason() {
        let value = serde_json::to_value(StopReason::RendererCrashed).unwrap();
        assert_eq!(value, "rendererCrashed");
    }
}
