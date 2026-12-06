//! Spec 019: no dead time in recordings.
//!
//! While an agent thinks the page is static and no input arrives. [`IdleCompactor`] maps
//! wall-clock capture times to video times so pauses longer than the idle threshold are
//! cut down to a short visible hold ([`IDLE_HOLD_MS`]); the next change resumes with the
//! timeline shifted, so the video has no gap. [`frame_change`] decides what counts as a
//! change: a repaint with identical pixels or a tiny difference (a blinking caret) is not
//! activity. The trailing hold of `record stop` ([`IdleCompactor::end`]) keeps the last
//! state visible for `tailMs` after the last activity. Pure and unit tested; the encoder
//! worker in `nautaz-cef` applies it.

use crate::recording::RecordIdle;

/// Still time kept visible before a pause is cut (at most the idle threshold).
pub const IDLE_HOLD_MS: u64 = 800;
/// Changed pixels up to which a repaint is "minor" (a blinking caret, a 1-px cursor
/// trail): it is encoded inside the hold but never counts as activity.
pub const IDLE_MINOR_CHANGE_PIXELS: usize = 256;

const NS_PER_MS: u64 = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameChange {
    /// Same pixels as the previous frame (CEF repainted without a visible change).
    Same,
    /// At most `minor` pixels differ.
    Minor,
    /// More than `minor` pixels differ: page activity (animation, video, navigation...).
    Major,
}

/// Compares two BGRA frames of the same size pixel by pixel, stopping as soon as the
/// difference is known to be major. Frames of different sizes are a major change.
pub fn frame_change(previous: &[u8], next: &[u8], minor: usize) -> FrameChange {
    if previous.len() != next.len() {
        return FrameChange::Major;
    }
    let mut changed = 0usize;
    // Fast path: compare 64-byte blocks, then the pixels of the blocks that differ.
    let blocks = previous.chunks(64).zip(next.chunks(64));
    for (a, b) in blocks {
        if a == b {
            continue;
        }
        for (pa, pb) in a.chunks(4).zip(b.chunks(4)) {
            if pa != pb {
                changed += 1;
                if changed > minor {
                    return FrameChange::Major;
                }
            }
        }
    }
    if changed == 0 {
        FrameChange::Same
    } else {
        FrameChange::Minor
    }
}

/// Wall-clock -> video-time mapping of one recording (all times in ns since start).
#[derive(Debug, Clone)]
pub struct IdleCompactor {
    enabled: bool,
    threshold_ns: u64,
    hold_ns: u64,
    last_activity: Option<u64>,
    skipped_ns: u64,
    skips: u64,
}

impl IdleCompactor {
    pub fn new(idle: RecordIdle, threshold_ms: u64) -> Self {
        let threshold_ns = threshold_ms.saturating_mul(NS_PER_MS);
        Self {
            enabled: idle == RecordIdle::Skip,
            threshold_ns,
            hold_ns: (IDLE_HOLD_MS * NS_PER_MS).min(threshold_ns),
            last_activity: None,
            skipped_ns: 0,
            skips: 0,
        }
    }

    /// Something changed at `wall` (a major repaint, an agent action, the overlay
    /// animating): cuts the pause that ended here if it exceeded the threshold and
    /// returns the video time of `wall`.
    pub fn activity(&mut self, wall: u64) -> u64 {
        if let Some(last) = self.last_activity {
            if self.enabled && wall > last {
                let gap = wall - last;
                if gap > self.threshold_ns {
                    self.skipped_ns += gap - self.hold_ns;
                    self.skips += 1;
                }
            }
            self.last_activity = Some(last.max(wall));
        } else {
            self.last_activity = Some(wall);
        }
        wall.saturating_sub(self.skipped_ns)
    }

    /// A frame without activity at `wall`: its video time while it is still inside the
    /// visible hold after the last activity, `None` once the pause is being cut (drop it).
    pub fn quiet(&self, wall: u64) -> Option<u64> {
        match self.last_activity {
            Some(last) if self.enabled && wall > last + self.hold_ns => None,
            _ => Some(wall.saturating_sub(self.skipped_ns)),
        }
    }

    /// Video time reached at `wall` without emitting anything (live status, the constant
    /// frame rate fill of the H.264 sink): stops advancing at the end of the hold.
    pub fn video_now(&self, wall: u64) -> u64 {
        let capped = match self.last_activity {
            Some(last) if self.enabled => wall.min(last + self.hold_ns),
            _ => wall,
        };
        capped.saturating_sub(self.skipped_ns)
    }

    /// Video end for a recording that stops at `wall`: everything recorded so far plus at
    /// least `tail_ns` of still after the last activity (bounded by the real time since
    /// it), or the normal hold when the pause was longer than the threshold.
    pub fn end(&self, wall: u64, tail_ns: u64) -> u64 {
        let Some(last) = self.last_activity.filter(|_| self.enabled) else {
            return wall.saturating_sub(self.skipped_ns);
        };
        let gap = wall.saturating_sub(last);
        if gap <= self.threshold_ns {
            return wall.saturating_sub(self.skipped_ns);
        }
        (last + gap.min(self.hold_ns.max(tail_ns))).saturating_sub(self.skipped_ns)
    }

    /// Total wall time cut from the video so far.
    pub fn skipped_ns(&self) -> u64 {
        self.skipped_ns
    }

    /// Number of pauses cut so far.
    pub fn skips(&self) -> u64 {
        self.skips
    }
}

/// How long `record stop` waits for the worker to finalize (flush, index, sha256 of the
/// file): 5 s plus 1 s per 64 MiB written, at most 2 min. The caller keeps pumping CEF.
pub fn record_stop_wait_ms(bytes: u64) -> u64 {
    (5_000 + bytes / (64 * 1024 * 1024) * 1_000).min(120_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = 1_000_000_000;
    const MS: u64 = 1_000_000;

    fn frame(pixels: usize, value: u8) -> Vec<u8> {
        vec![value; pixels * 4]
    }

    #[test]
    fn frame_change_ignores_identical_and_tiny_repaints() {
        let a = frame(1280 * 800, 10);
        assert_eq!(frame_change(&a, &a.clone(), 256), FrameChange::Same);
        let mut caret = a.clone();
        for row in 0..40 {
            let pixel = (row * 1280 + 300) * 4;
            caret[pixel..pixel + 8].copy_from_slice(&[0, 0, 0, 255, 0, 0, 0, 255]);
        }
        assert_eq!(frame_change(&a, &caret, 256), FrameChange::Minor);
        let mut big = a.clone();
        big[..400 * 4].fill(200);
        assert_eq!(frame_change(&a, &big, 256), FrameChange::Major);
        assert_eq!(
            frame_change(&a, &frame(10, 10), 256),
            FrameChange::Major,
            "a size change is a change"
        );
    }

    #[test]
    fn short_pauses_are_kept_long_pauses_are_cut_to_the_hold() {
        let mut idle = IdleCompactor::new(RecordIdle::Skip, 1_500);
        assert_eq!(idle.activity(0), 0);
        // 1.2 s pause: below the threshold, kept as is.
        assert_eq!(idle.activity(1_200 * MS), 1_200 * MS);
        assert_eq!(idle.skips(), 0);
        // 20 s of thinking: cut down to the 0.8 s hold.
        assert_eq!(idle.activity(21_200 * MS), 2_000 * MS);
        assert_eq!(idle.skipped_ns(), 19_200 * MS);
        assert_eq!(idle.skips(), 1);
        // The timeline keeps running normally after the resume.
        assert_eq!(idle.activity(21_300 * MS), 2_100 * MS);
    }

    #[test]
    fn quiet_frames_inside_the_hold_are_kept_then_dropped() {
        let mut idle = IdleCompactor::new(RecordIdle::Skip, 1_500);
        idle.activity(0);
        assert_eq!(idle.quiet(500 * MS), Some(500 * MS));
        assert_eq!(idle.quiet(800 * MS), Some(800 * MS));
        assert_eq!(idle.quiet(801 * MS), None);
        assert_eq!(idle.quiet(10 * S), None);
        // Video time stops at the end of the hold while nothing happens.
        assert_eq!(idle.video_now(400 * MS), 400 * MS);
        assert_eq!(idle.video_now(60 * S), 800 * MS);
        // Monotonic: the resume frame comes right after the last kept quiet frame.
        let resumed = idle.activity(10 * S);
        assert!(resumed >= 800 * MS, "{resumed}");
        // A pause between the hold and the threshold is kept whole, even though the
        // quiet frames after the hold were dropped.
        let mut idle = IdleCompactor::new(RecordIdle::Skip, 1_500);
        idle.activity(0);
        assert_eq!(idle.quiet(1_000 * MS), None);
        assert_eq!(idle.activity(1_400 * MS), 1_400 * MS);
    }

    #[test]
    fn keep_mode_is_the_wall_clock() {
        let mut idle = IdleCompactor::new(RecordIdle::Keep, 1_500);
        idle.activity(0);
        assert_eq!(idle.quiet(30 * S), Some(30 * S));
        assert_eq!(idle.activity(60 * S), 60 * S);
        assert_eq!(idle.video_now(90 * S), 90 * S);
        assert_eq!(idle.end(90 * S, 2 * S), 90 * S);
        assert_eq!((idle.skips(), idle.skipped_ns()), (0, 0));
    }

    #[test]
    fn tail_keeps_the_last_state_visible_after_the_last_activity() {
        let mut idle = IdleCompactor::new(RecordIdle::Skip, 1_500);
        idle.activity(0);
        idle.activity(10 * S);
        // Stop right after the last action: the 2 s tail runs fully.
        assert_eq!(idle.end(12 * S, 2 * S), 12 * S - idle.skipped_ns());
        // Stop after a long pause: 2 s of the final state, not the whole pause.
        assert_eq!(idle.end(40 * S, 2 * S), 12 * S - idle.skipped_ns());
        // No tail: the normal hold.
        assert_eq!(
            idle.end(40 * S, 0),
            10 * S + IDLE_HOLD_MS * MS - idle.skipped_ns()
        );
        // The page still changing at the end: everything up to the stop.
        assert_eq!(idle.end(11 * S, 2 * S), 11 * S - idle.skipped_ns());
    }

    #[test]
    fn hold_never_exceeds_the_threshold() {
        let mut idle = IdleCompactor::new(RecordIdle::Skip, 500);
        idle.activity(0);
        assert_eq!(idle.activity(5 * S), 500 * MS);
    }

    #[test]
    fn stop_wait_scales_with_the_file_and_is_bounded() {
        assert_eq!(record_stop_wait_ms(0), 5_000);
        assert_eq!(record_stop_wait_ms(1024 * 1024 * 1024), 21_000);
        assert_eq!(record_stop_wait_ms(u64::MAX), 120_000);
    }
}
