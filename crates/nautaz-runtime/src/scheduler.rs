//! Spec 016: pure scheduling model of cooperative command execution.
//!
//! The desktop window runs every command as a cooperative [`crate::cooperative::Task`]
//! on the UI thread. A task gives the thread back whenever it waits (a CEF pump or a
//! short sleep); the driver decides, per frame, whether to keep resuming it or to let
//! egui paint. This module holds the decisions only (no coroutine, no CEF, no clock of
//! its own), so they are tested with fake instants:
//!
//! * [`Slice`]: the UI-thread time one frame may spend on command work, and what to do
//!   after each yield (resume now, sleep inside the slice, or end the slice);
//! * [`Planner`]: arrival order with two lanes — engine-bound jobs one at a time, and
//!   page-local input of other spaces alongside; per-space order always kept; `cancel`
//!   (priority) never waits; once closing, nothing new starts.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Default UI-thread budget per frame for command work: half a 60 Hz frame, so egui keeps
/// painting even when a command waits on the page.
pub const DEFAULT_SLICE: Duration = Duration::from_millis(8);

/// What a suspended task waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Yield {
    /// One CEF message-loop pump (`do_message_loop_work`), then resume.
    Pump,
    /// Resume at (or after) this instant; the task's own timeouts stay wall-clock.
    Sleep(Instant),
}

/// The driver's next move after a yield.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Pump if asked, then resume right away (inside the slice).
    Resume,
    /// Sleep this long (it ends inside the slice), then resume.
    SleepThenResume(Duration),
    /// Give the thread back to the UI; wake again after `wake_in` (zero = next frame).
    EndSlice { wake_in: Duration },
}

/// One frame's budget for command work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slice {
    deadline: Instant,
}

impl Slice {
    pub fn new(start: Instant, budget: Duration) -> Self {
        Self {
            deadline: start + budget,
        }
    }

    pub fn deadline(&self) -> Instant {
        self.deadline
    }

    /// Whether `now` is still inside the slice.
    pub fn open(&self, now: Instant) -> bool {
        now < self.deadline
    }

    /// The move after a task yielded `yielded` at `now`.
    pub fn after(&self, now: Instant, yielded: Yield) -> Step {
        if !self.open(now) {
            let wake_in = match yielded {
                Yield::Pump => Duration::ZERO,
                Yield::Sleep(due) => due.saturating_duration_since(now),
            };
            return Step::EndSlice { wake_in };
        }
        match yielded {
            Yield::Pump => Step::Resume,
            Yield::Sleep(due) if due <= now => Step::Resume,
            Yield::Sleep(due) if due <= self.deadline => Step::SleepThenResume(due - now),
            Yield::Sleep(due) => Step::EndSlice { wake_in: due - now },
        }
    }
}

/// How a new job enters the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// Answer it now, before anything queued (control plane: `cancel`).
    Immediate,
    /// Wait for its turn (global FIFO).
    Queued,
    /// The window is closing: refuse it.
    Rejected,
}

/// What a job touches: one space, or the whole engine (`space.create`, `capabilities`,
/// `memory`, `layout`, `shutdown`...).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    Space(String),
    Global,
}

/// The lane a job starts in.
#[derive(Debug, PartialEq, Eq)]
pub enum Start<J> {
    /// The engine-bound lane: one at a time, holds the engine.
    Main(J),
    /// A page-local input job (spec 016 D1b) that owns its page handles and never borrows
    /// the engine, so it may run while another space's command waits.
    Side(J),
}

struct Entry<J> {
    job: J,
    scope: Scope,
    side: bool,
}

/// Spec 016 D1b: two lanes over one arrival order.
///
/// * Main lane: engine-bound jobs, strictly FIFO among themselves, one at a time.
/// * Side lane: page-local input jobs (`mouseMove`, `wheel`, `scrollBy`, `touch` on a
///   space without evidence). One per space at a time; any number across spaces.
/// * Per space, every job (either lane) keeps arrival order: nothing overtakes an earlier
///   job of its own space, and nothing starts on a space while a job of that space runs.
/// * A global job is a barrier: it starts only when no side job runs, and no side job
///   overtakes a queued global job.
pub struct Planner<J> {
    jobs: VecDeque<Entry<J>>,
    main: Option<Scope>,
    side: Vec<String>,
    closing: bool,
}

impl<J> Default for Planner<J> {
    fn default() -> Self {
        Self {
            jobs: VecDeque::new(),
            main: None,
            side: Vec::new(),
            closing: false,
        }
    }
}

impl<J> Planner<J> {
    /// Like an admission; `side` marks a side-lane candidate (page-local input).
    pub fn admit(
        &mut self,
        job: J,
        scope: Scope,
        side: bool,
        priority: bool,
    ) -> (Admission, Option<J>) {
        if priority {
            return (Admission::Immediate, Some(job));
        }
        if self.closing {
            return (Admission::Rejected, Some(job));
        }
        self.jobs.push_back(Entry { job, scope, side });
        (Admission::Queued, None)
    }

    /// The next job allowed to start now (first in arrival order), if any. `side_ok` is
    /// asked at start time whether a side candidate may still run in the side lane (for
    /// example its space started recording evidence meanwhile); if not, it is a main-lane job.
    pub fn next(&mut self, side_ok: impl Fn(&J) -> bool) -> Option<Start<J>> {
        if self.closing {
            return None;
        }
        let busy = |space: &str, main: &Option<Scope>, side: &[String]| {
            main.as_ref() == Some(&Scope::Space(space.to_owned()))
                || side.iter().any(|s| s == space)
        };
        // Spaces with an earlier job still queued, an earlier queued global job, and
        // whether an earlier main-lane job is still queued (main lane is FIFO).
        let mut blocked: Vec<&str> = Vec::new();
        let mut global_ahead = false;
        let mut main_ahead = false;
        let mut pick = None;
        let mut as_side = false;
        for (index, entry) in self.jobs.iter().enumerate() {
            let side = entry.side && side_ok(&entry.job);
            let startable = match (&entry.scope, side) {
                (Scope::Space(space), true) => {
                    !global_ahead
                        && self.main.as_ref() != Some(&Scope::Global)
                        && !blocked.contains(&space.as_str())
                        && !busy(space, &self.main, &self.side)
                }
                (Scope::Space(space), false) => {
                    self.main.is_none()
                        && !main_ahead
                        && !global_ahead
                        && !blocked.contains(&space.as_str())
                        && !busy(space, &self.main, &self.side)
                }
                (Scope::Global, _) => {
                    self.main.is_none() && !main_ahead && !global_ahead && self.side.is_empty()
                }
            };
            if startable {
                pick = Some(index);
                as_side = side;
                break;
            }
            match &entry.scope {
                Scope::Space(space) => blocked.push(space),
                Scope::Global => global_ahead = true,
            }
            if !side {
                main_ahead = true;
            }
        }
        let entry = self.jobs.remove(pick?)?;
        if as_side {
            if let Scope::Space(space) = &entry.scope {
                self.side.push(space.clone());
            }
            Some(Start::Side(entry.job))
        } else {
            self.main = Some(entry.scope);
            Some(Start::Main(entry.job))
        }
    }

    pub fn finish_main(&mut self) {
        self.main = None;
    }

    pub fn finish_side(&mut self, space: &str) {
        if let Some(index) = self.side.iter().position(|s| s == space) {
            self.side.remove(index);
        }
    }

    pub fn main_running(&self) -> bool {
        self.main.is_some()
    }

    pub fn side_running(&self) -> usize {
        self.side.len()
    }

    pub fn queued(&self) -> usize {
        self.jobs.len()
    }

    /// Stop starting jobs; returns the queued ones.
    pub fn close(&mut self) -> Vec<J> {
        self.closing = true;
        self.jobs.drain(..).map(|e| e.job).collect()
    }

    pub fn closing(&self) -> bool {
        self.closing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(base: Instant, ms: u64) -> Instant {
        base + Duration::from_millis(ms)
    }

    #[test]
    fn s016_pump_inside_the_slice_resumes_right_away() {
        let t0 = Instant::now();
        let slice = Slice::new(t0, Duration::from_millis(8));
        assert_eq!(slice.after(at(t0, 3), Yield::Pump), Step::Resume);
    }

    #[test]
    fn s016_pump_after_the_budget_ends_the_slice_for_the_next_frame() {
        let t0 = Instant::now();
        let slice = Slice::new(t0, Duration::from_millis(8));
        assert_eq!(
            slice.after(at(t0, 8), Yield::Pump),
            Step::EndSlice {
                wake_in: Duration::ZERO
            }
        );
        assert_eq!(
            slice.after(at(t0, 30), Yield::Pump),
            Step::EndSlice {
                wake_in: Duration::ZERO
            }
        );
    }

    #[test]
    fn s016_short_sleep_inside_the_slice_sleeps_then_resumes() {
        let t0 = Instant::now();
        let slice = Slice::new(t0, Duration::from_millis(8));
        assert_eq!(
            slice.after(at(t0, 2), Yield::Sleep(at(t0, 4))),
            Step::SleepThenResume(Duration::from_millis(2))
        );
        // Ending exactly at the deadline still fits.
        assert_eq!(
            slice.after(at(t0, 6), Yield::Sleep(at(t0, 8))),
            Step::SleepThenResume(Duration::from_millis(2))
        );
    }

    #[test]
    fn s016_sleep_past_the_slice_gives_the_thread_back_until_it_is_due() {
        let t0 = Instant::now();
        let slice = Slice::new(t0, Duration::from_millis(8));
        assert_eq!(
            slice.after(at(t0, 2), Yield::Sleep(at(t0, 302))),
            Step::EndSlice {
                wake_in: Duration::from_millis(300)
            }
        );
    }

    #[test]
    fn s016_overdue_sleep_resumes_like_a_pump() {
        let t0 = Instant::now();
        let slice = Slice::new(t0, Duration::from_millis(8));
        assert_eq!(
            slice.after(at(t0, 5), Yield::Sleep(at(t0, 1))),
            Step::Resume
        );
        // ...but never past the budget.
        assert_eq!(
            slice.after(at(t0, 9), Yield::Sleep(at(t0, 1))),
            Step::EndSlice {
                wake_in: Duration::ZERO
            }
        );
    }

    fn sp(id: &str) -> Scope {
        Scope::Space(id.into())
    }

    #[test]
    fn s016_side_input_on_another_space_runs_while_a_command_waits() {
        let mut p = Planner::default();
        p.admit("A:wait", sp("A"), false, false);
        p.admit("B:mouseMove", sp("B"), true, false);
        assert_eq!(p.next(|_| true), Some(Start::Main("A:wait")));
        assert_eq!(p.next(|_| true), Some(Start::Side("B:mouseMove")));
        assert_eq!(p.side_running(), 1);
        assert!(p.main_running());
    }

    #[test]
    fn s016_side_input_never_overtakes_its_own_space() {
        let mut p = Planner::default();
        p.admit("A:wait", sp("A"), false, false);
        p.admit("A:mouseMove", sp("A"), true, false);
        assert_eq!(p.next(|_| true), Some(Start::Main("A:wait")));
        // Same space as the running command: waits for it.
        assert_eq!(p.next(|_| true), None);
        p.finish_main();
        assert_eq!(p.next(|_| true), Some(Start::Side("A:mouseMove")));
    }

    #[test]
    fn s016_side_input_does_not_overtake_an_earlier_queued_job_of_its_space() {
        let mut p = Planner::default();
        p.admit("A:wait", sp("A"), false, false);
        p.admit("B:click", sp("B"), false, false);
        p.admit("B:mouseMove", sp("B"), true, false);
        p.admit("C:mouseMove", sp("C"), true, false);
        assert_eq!(p.next(|_| true), Some(Start::Main("A:wait")));
        // B's click is queued behind A's wait (main lane); B's move must follow the click.
        assert_eq!(p.next(|_| true), Some(Start::Side("C:mouseMove")));
        assert_eq!(p.next(|_| true), None);
        p.finish_main();
        assert_eq!(p.next(|_| true), Some(Start::Main("B:click")));
        assert_eq!(p.next(|_| true), None);
        p.finish_main();
        assert_eq!(p.next(|_| true), Some(Start::Side("B:mouseMove")));
    }

    #[test]
    fn s016_a_command_waits_for_side_input_running_on_its_space() {
        let mut p = Planner::default();
        p.admit("B:touch", sp("B"), true, false);
        p.admit("B:snapshot", sp("B"), false, false);
        p.admit("A:text", sp("A"), false, false);
        assert_eq!(p.next(|_| true), Some(Start::Side("B:touch")));
        // Main lane is FIFO: B:snapshot heads it and B is busy, so A:text waits too.
        assert_eq!(p.next(|_| true), None);
        p.finish_side("B");
        assert_eq!(p.next(|_| true), Some(Start::Main("B:snapshot")));
    }

    #[test]
    fn s016_side_jobs_serialize_per_space_and_run_across_spaces() {
        let mut p = Planner::default();
        p.admit("A:move1", sp("A"), true, false);
        p.admit("A:move2", sp("A"), true, false);
        p.admit("B:move1", sp("B"), true, false);
        assert_eq!(p.next(|_| true), Some(Start::Side("A:move1")));
        assert_eq!(p.next(|_| true), Some(Start::Side("B:move1")));
        assert_eq!(p.next(|_| true), None);
        p.finish_side("A");
        assert_eq!(p.next(|_| true), Some(Start::Side("A:move2")));
    }

    #[test]
    fn s016_global_jobs_are_barriers_for_the_side_lane() {
        let mut p = Planner::default();
        p.admit("A:touch", sp("A"), true, false);
        p.admit("space.create", Scope::Global, false, false);
        p.admit("B:mouseMove", sp("B"), true, false);
        assert_eq!(p.next(|_| true), Some(Start::Side("A:touch")));
        // The global job waits for running side input; later input waits for it.
        assert_eq!(p.next(|_| true), None);
        p.finish_side("A");
        assert_eq!(p.next(|_| true), Some(Start::Main("space.create")));
        assert_eq!(p.next(|_| true), None);
        p.finish_main();
        assert_eq!(p.next(|_| true), Some(Start::Side("B:mouseMove")));
    }

    #[test]
    fn s016_a_side_candidate_that_lost_its_lane_runs_in_the_main_lane() {
        let mut p = Planner::default();
        p.admit("A:evidence.start", sp("A"), false, false);
        p.admit("A:mouseMove", sp("A"), true, false);
        p.admit("B:mouseMove", sp("B"), true, false);
        let lane_ok = |job: &&str| !job.starts_with("A:");
        assert_eq!(p.next(lane_ok), Some(Start::Main("A:evidence.start")));
        assert_eq!(p.next(lane_ok), Some(Start::Side("B:mouseMove")));
        assert_eq!(p.next(lane_ok), None);
        p.finish_main();
        // A records evidence now: its move goes through the engine (main lane).
        assert_eq!(p.next(lane_ok), Some(Start::Main("A:mouseMove")));
    }

    #[test]
    fn s016_planner_closing_rejects_and_starts_nothing() {
        let mut p = Planner::default();
        p.admit("A:wait", sp("A"), false, false);
        p.admit("B:mouseMove", sp("B"), true, false);
        assert_eq!(p.next(|_| true), Some(Start::Main("A:wait")));
        assert_eq!(p.close(), vec!["B:mouseMove"]);
        assert_eq!(
            p.admit("C:move", sp("C"), true, false),
            (Admission::Rejected, Some("C:move"))
        );
        assert_eq!(
            p.admit("cancel", Scope::Global, false, true),
            (Admission::Immediate, Some("cancel"))
        );
        p.finish_main();
        assert_eq!(p.next(|_| true), None);
    }
}
