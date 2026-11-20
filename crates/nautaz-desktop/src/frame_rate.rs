//! Spec 016: OSR paint rate of each space in the window.
//!
//! A space the window draws paints at `NAUTAZ_WINDOW_FPS` (default
//! [`DEFAULT_WINDOW_FPS`]); one it does not draw (hidden behind a maximized space, filtered
//! out, scrolled away) keeps the engine's creation rate, like `serve`/headless. A space
//! keeps the higher rate for [`UNDRAWN_GRACE`] after its last draw, so scrolling the grid
//! does not flap the rate.
use std::time::{Duration, Instant};

pub const ENV_WINDOW_FPS: &str = "NAUTAZ_WINDOW_FPS";
/// Chosen from `docs/benchmarks-desktop-render.md` (spec 016 section).
pub const DEFAULT_WINDOW_FPS: i32 = 30;
pub const UNDRAWN_GRACE: Duration = Duration::from_secs(1);

/// `NAUTAZ_WINDOW_FPS`: an integer 1..=60 (CEF's range); anything else is the default.
pub fn parse_window_fps(value: Option<&str>) -> i32 {
    value
        .and_then(|v| v.trim().parse::<i32>().ok())
        .filter(|fps| (1..=60).contains(fps))
        .unwrap_or(DEFAULT_WINDOW_FPS)
}

pub fn window_fps_from_env() -> i32 {
    parse_window_fps(std::env::var(ENV_WINDOW_FPS).ok().as_deref())
}

/// The rate a space should paint at, given when it was last drawn.
pub fn desired_rate(last_drawn: Option<Instant>, now: Instant, window_fps: i32, base: i32) -> i32 {
    match last_drawn {
        Some(drawn) if now.saturating_duration_since(drawn) < UNDRAWN_GRACE => window_fps,
        _ => base,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s016_window_fps_accepts_cef_range_only() {
        assert_eq!(parse_window_fps(None), DEFAULT_WINDOW_FPS);
        assert_eq!(parse_window_fps(Some("60")), 60);
        assert_eq!(parse_window_fps(Some(" 24 ")), 24);
        assert_eq!(parse_window_fps(Some("1")), 1);
        for bad in ["0", "61", "-5", "fast", "", "30.5"] {
            assert_eq!(parse_window_fps(Some(bad)), DEFAULT_WINDOW_FPS, "{bad}");
        }
    }

    #[test]
    fn s016_drawn_spaces_paint_at_the_window_rate_others_at_the_base() {
        let now = Instant::now();
        assert_eq!(desired_rate(Some(now), now, 30, 15), 30);
        assert_eq!(desired_rate(None, now, 30, 15), 15);
    }

    #[test]
    fn s016_a_space_keeps_the_window_rate_briefly_after_its_last_draw() {
        let drawn = Instant::now();
        assert_eq!(
            desired_rate(Some(drawn), drawn + Duration::from_millis(900), 60, 15),
            60
        );
        assert_eq!(desired_rate(Some(drawn), drawn + UNDRAWN_GRACE, 60, 15), 15);
    }

    #[test]
    fn s016_a_lower_window_rate_is_honoured_for_drawn_spaces() {
        let now = Instant::now();
        assert_eq!(desired_rate(Some(now), now, 10, 15), 10);
    }
}
