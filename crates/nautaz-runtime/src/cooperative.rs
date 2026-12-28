//! Spec 016: cooperative command tasks for a UI thread that must keep painting.
//!
//! Engine code that waits on the page (probes, DevTools, fresh frames, PDF callbacks,
//! touch/drag pacing...) calls [`pump`] and [`sleep`] instead of
//! `do_message_loop_work()`/`thread::sleep` directly. Outside a task (`serve`, stdin
//! `--service`, headless) both behave exactly as before. Inside a [`Task`] (the desktop
//! window) they suspend the task: the driver pumps CEF on the UI thread's own stack,
//! resumes the task while the frame's [`Slice`] lasts and otherwise lets egui paint and
//! resumes it next frame. Results stay where CEF callbacks put them (shared state), so no
//! nested message loop is needed and the command code keeps its shape.
//!
//! A task is a stackful coroutine (`corosensei`) on the same OS thread: CEF thread
//! affinity is unchanged, and CEF's message loop itself only runs on the driver's stack.
use crate::scheduler::{Slice, Step, Yield};
use corosensei::stack::DefaultStack;
#[cfg(any(unix, test))]
use corosensei::stack::Stack;
#[cfg(unix)]
use corosensei::stack::StackPointer;
use corosensei::{Coroutine, CoroutineResult, Yielder};
use std::cell::Cell;
use std::time::{Duration, Instant};

/// Stack of one task: commands call into CEF (creating a browser, input, JavaScript).
/// Reserved lazily by the OS; only one task runs at a time.
pub const TASK_STACK_BYTES: usize = 16 * 1024 * 1024;

type TaskYielder = Yielder<(), Yield>;

thread_local! {
    /// The yielder of the task running on this thread's current stack (null outside).
    static CURRENT: Cell<*const TaskYielder> = const { Cell::new(std::ptr::null()) };
}

/// Whether the caller runs inside a cooperative task.
pub fn in_task() -> bool {
    CURRENT.with(|c| !c.get().is_null())
}

/// One pump of the message loop: inside a task, yield and let the driver pump; outside,
/// run `fallback` (the caller's `do_message_loop_work`).
pub fn pump(fallback: impl FnOnce()) {
    if !suspend(Yield::Pump) {
        fallback();
    }
}

/// Wait `duration`: inside a task, yield until it is due; outside, `thread::sleep`.
pub fn sleep(duration: Duration) {
    if !suspend(Yield::Sleep(Instant::now() + duration)) {
        std::thread::sleep(duration);
    }
}

/// Runs CPU-bound `work` (PNG encoding, stitching) on a scoped worker thread while the
/// task yields, so the UI keeps painting; outside a task it runs inline as before.
pub fn offload<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    if !in_task() {
        return work();
    }
    std::thread::scope(|scope| {
        let worker = scope.spawn(work);
        while !worker.is_finished() {
            sleep(Duration::from_millis(1));
        }
        match worker.join() {
            Ok(value) => value,
            Err(panic) => std::panic::resume_unwind(panic),
        }
    })
}

/// Mapped bytes above the first frame of a task. Chromium samples the stack at any time (its
/// heap profiler, crash keys): `TraceStackFramePointers` follows frame pointers up to 100 000
/// bytes ahead and scans 8 KiB more, bounded by the thread's stack, not by this one. Without
/// room above, it read past the mapping and the whole window died with SIGSEGV.
#[cfg(unix)]
const TRACE_MARGIN: usize = 128 * 1024;

/// A task's stack with [`TRACE_MARGIN`] left unused, and zeroed, above it.
#[cfg(unix)]
struct TaskStack(DefaultStack);

#[cfg(unix)]
impl TaskStack {
    fn new(size: usize) -> std::io::Result<Self> {
        DefaultStack::new(size + TRACE_MARGIN).map(Self)
    }
}

// SAFETY: a sub-range of a valid stack: same guard page and limit, a lower base that keeps the
// alignment (the margin is a multiple of the page size) and at least `size` usable bytes.
#[cfg(unix)]
unsafe impl Stack for TaskStack {
    fn base(&self) -> StackPointer {
        StackPointer::new(self.0.base().get() - TRACE_MARGIN).expect("inside the mapping")
    }

    fn limit(&self) -> StackPointer {
        self.0.limit()
    }
}

/// Windows records the bounds of the current stack, and stack walks respect them.
#[cfg(not(unix))]
type TaskStack = DefaultStack;

/// Runs `work` on the thread's own stack: inside a task, on the driver's stack (the task is
/// suspended meanwhile, nothing else runs); outside, inline. For native calls that walk the
/// stack up to the thread's bounds, like Chromium's `StackTrace` when it creates a profile on
/// disk (spec 042-B: a QA profile opened from the window crashed with SIGSEGV there).
pub fn on_thread_stack<T>(work: impl FnOnce() -> T) -> T {
    let yielder = CURRENT.with(|c| c.replace(std::ptr::null()));
    if yielder.is_null() {
        return work();
    }
    let _restore = Restore(yielder);
    /// Same thread throughout: corosensei's `Send` bound only keeps the yielder from
    /// escaping to another thread, and `work` never sees it.
    struct SameThread<F>(F);
    // SAFETY: `on_parent_stack` runs the closure on this same thread, synchronously.
    unsafe impl<F> Send for SameThread<F> {}
    impl<F: FnOnce() -> T, T> SameThread<F> {
        fn run(self) -> T {
            (self.0)()
        }
    }
    let job = SameThread(work);
    // SAFETY: `yielder` is the live yielder of the coroutine whose stack we are on (see
    // `suspend`); CURRENT is null while the closure runs and restored on return or unwind.
    unsafe { (*yielder).on_parent_stack(move || job.run()) }
}

/// Suspends the current task with `yielded`; `false` when not inside a task.
fn suspend(yielded: Yield) -> bool {
    // Cleared while suspended: code the driver runs meanwhile is outside any task.
    let yielder = CURRENT.with(|c| c.replace(std::ptr::null()));
    if yielder.is_null() {
        return false;
    }
    // SAFETY: CURRENT only holds the yielder of the coroutine whose stack we are on
    // (set by its body, cleared before every switch away and when the body ends), and
    // that yielder lives as long as the coroutine body.
    unsafe { (*yielder).suspend(yielded) };
    CURRENT.with(|c| c.set(yielder));
    true
}

/// Restores CURRENT when a task body ends, normally or by unwinding.
struct Restore(*const TaskYielder);

impl Drop for Restore {
    fn drop(&mut self) {
        CURRENT.with(|c| c.set(self.0));
    }
}

/// Result of polling a task for one slice.
#[derive(Debug, PartialEq, Eq)]
pub enum Poll<R> {
    Ready(R),
    /// Still waiting; poll again after `wake_in` (zero = next frame).
    Pending {
        wake_in: Duration,
    },
}

/// A command running as a stackful coroutine on the UI thread.
pub struct Task<R> {
    coroutine: Coroutine<(), Yield, R, TaskStack>,
    waiting: Option<Yield>,
    longest_run: Duration,
    busy: Duration,
    /// The coroutine stack as `[limit, base)`, to check where code runs.
    #[cfg(test)]
    stack_range: (usize, usize),
}

impl<R: 'static> Task<R> {
    /// Prepares `work` to run cooperatively; it starts on the first [`Task::poll`].
    pub fn spawn(work: impl FnOnce() -> R + 'static) -> std::io::Result<Self> {
        let stack = TaskStack::new(TASK_STACK_BYTES)?;
        #[cfg(test)]
        let stack_range = (stack.limit().get(), stack.base().get());
        let coroutine = Coroutine::with_stack(stack, move |yielder: &TaskYielder, ()| {
            let _restore = Restore(CURRENT.with(|c| c.replace(yielder as *const TaskYielder)));
            work()
        });
        Ok(Self {
            coroutine,
            waiting: None,
            longest_run: Duration::ZERO,
            busy: Duration::ZERO,
            #[cfg(test)]
            stack_range,
        })
    }

    /// Runs the task inside `slice`, calling `pump_once` for every [`pump`] it asks for.
    /// Panics of the task propagate to the caller.
    pub fn poll(&mut self, slice: &Slice, pump_once: &mut dyn FnMut()) -> Poll<R> {
        loop {
            if let Some(yielded) = self.waiting.take() {
                match slice.after(Instant::now(), yielded) {
                    Step::Resume => {
                        if yielded == Yield::Pump {
                            pump_once();
                        }
                    }
                    Step::SleepThenResume(duration) => std::thread::sleep(duration),
                    Step::EndSlice { wake_in } => {
                        self.waiting = Some(yielded);
                        return Poll::Pending { wake_in };
                    }
                }
            }
            let outer = CURRENT.with(|c| c.replace(std::ptr::null()));
            let started = Instant::now();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.coroutine.resume(())
            }));
            let ran = started.elapsed();
            CURRENT.with(|c| c.set(outer));
            self.busy += ran;
            self.longest_run = self.longest_run.max(ran);
            match result {
                Ok(CoroutineResult::Return(value)) => return Poll::Ready(value),
                Ok(CoroutineResult::Yield(yielded)) => self.waiting = Some(yielded),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
    }

    /// Longest single run of the task's own code between two yields (UI-thread block).
    pub fn longest_run(&self) -> Duration {
        self.longest_run
    }

    /// Total UI-thread time spent in the task's own code so far.
    pub fn busy(&self) -> Duration {
        self.busy
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn drive<R: 'static>(task: &mut Task<R>, budget_ms: u64, pump_once: &mut dyn FnMut()) -> R {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let slice = Slice::new(Instant::now(), Duration::from_millis(budget_ms));
            match task.poll(&slice, pump_once) {
                Poll::Ready(value) => return value,
                Poll::Pending { wake_in } => {
                    assert!(Instant::now() < deadline, "task never finished");
                    // A frame of the UI: paint, then wait until the task is due.
                    std::thread::sleep(wake_in.min(Duration::from_millis(4)));
                }
            }
        }
    }

    #[test]
    fn s016_outside_a_task_pump_runs_the_fallback_and_sleep_sleeps() {
        assert!(!in_task());
        let mut pumped = 0;
        pump(|| pumped += 1);
        assert_eq!(pumped, 1);
        let start = Instant::now();
        sleep(Duration::from_millis(5));
        assert!(start.elapsed() >= Duration::from_millis(5));
    }

    #[test]
    fn s016_inside_a_task_the_driver_pumps_never_the_fallback() {
        let fallback = Rc::new(Cell::new(0));
        let seen = fallback.clone();
        let mut task = Task::spawn(move || {
            assert!(in_task());
            for _ in 0..3 {
                pump(|| seen.set(seen.get() + 1));
            }
            "done"
        })
        .unwrap();
        let mut driver_pumps = 0;
        assert_eq!(drive(&mut task, 8, &mut || driver_pumps += 1), "done");
        assert_eq!(driver_pumps, 3);
        assert_eq!(fallback.get(), 0);
        assert!(!in_task());
    }

    #[test]
    fn s016_a_task_waits_for_state_its_pumps_produce_like_a_probe() {
        // The "renderer" answers after the fifth pump; the task polls shared state.
        let answer = Rc::new(RefCell::new(None::<String>));
        let reader = answer.clone();
        let mut task = Task::spawn(move || {
            loop {
                pump(|| {});
                if let Some(value) = reader.borrow_mut().take() {
                    return value;
                }
                sleep(Duration::from_millis(1));
            }
        })
        .unwrap();
        let mut pumps = 0;
        let value = drive(&mut task, 8, &mut || {
            pumps += 1;
            if pumps == 5 {
                *answer.borrow_mut() = Some("probe payload".into());
            }
        });
        assert_eq!(value, "probe payload");
        assert_eq!(pumps, 5);
    }

    #[test]
    fn s016_a_slice_gives_the_thread_back_while_the_task_still_waits() {
        let mut task = Task::spawn(|| {
            let end = Instant::now() + Duration::from_millis(200);
            while Instant::now() < end {
                pump(|| {});
            }
        })
        .unwrap();
        let start = Instant::now();
        let slice = Slice::new(start, Duration::from_millis(5));
        assert_eq!(
            task.poll(&slice, &mut || {}),
            Poll::Pending {
                wake_in: Duration::ZERO
            }
        );
        // Budget plus one pump-to-yield round, never the 200 ms wait.
        assert!(
            start.elapsed() < Duration::from_millis(30),
            "{:?}",
            start.elapsed()
        );
    }

    #[test]
    fn s016_a_long_sleep_ends_the_slice_with_its_wake_time() {
        let mut task = Task::spawn(|| sleep(Duration::from_millis(120))).unwrap();
        let start = Instant::now();
        let slice = Slice::new(start, Duration::from_millis(8));
        match task.poll(&slice, &mut || {}) {
            Poll::Pending { wake_in } => {
                assert!(
                    wake_in > Duration::from_millis(100) && wake_in <= Duration::from_millis(120)
                );
            }
            Poll::Ready(()) => panic!("a 120 ms sleep cannot finish in an 8 ms slice"),
        }
        assert!(start.elapsed() < Duration::from_millis(20));
        // Polling early does not resume it.
        match task.poll(
            &Slice::new(Instant::now(), Duration::from_millis(8)),
            &mut || {},
        ) {
            Poll::Pending { .. } => {}
            Poll::Ready(()) => panic!("resumed before it was due"),
        }
        drive(&mut task, 8, &mut || {});
        assert!(start.elapsed() >= Duration::from_millis(120));
    }

    #[test]
    fn s016_timeouts_are_wall_clock_even_with_sparse_slices() {
        // A wait loop with a 60 ms timeout polled with 1 ms slices every ~4 ms: it times
        // out after 60 ms of wall time, not after 60 ms of slices.
        let mut task = Task::spawn(|| {
            let start = Instant::now();
            let deadline = start + Duration::from_millis(60);
            loop {
                pump(|| {});
                if Instant::now() >= deadline {
                    return start.elapsed();
                }
                sleep(Duration::from_millis(2));
            }
        })
        .unwrap();
        let start = Instant::now();
        let waited = drive(&mut task, 1, &mut || {});
        assert!(waited >= Duration::from_millis(60));
        assert!(
            start.elapsed() < Duration::from_millis(200),
            "{:?}",
            start.elapsed()
        );
    }

    #[test]
    fn s016_cancellation_set_between_slices_is_seen_at_the_next_resume() {
        let cancelled = Rc::new(Cell::new(false));
        let flag = cancelled.clone();
        let mut task = Task::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                pump(|| {});
                if flag.get() {
                    return Err("CANCELLED");
                }
                if Instant::now() >= deadline {
                    return Ok("WAIT_TIMEOUT");
                }
                sleep(Duration::from_millis(2));
            }
        })
        .unwrap();
        let start = Instant::now();
        assert!(matches!(
            task.poll(
                &Slice::new(Instant::now(), Duration::from_millis(3)),
                &mut || {}
            ),
            Poll::Pending { .. }
        ));
        // The listener thread (or stdin) cancels while the UI paints.
        cancelled.set(true);
        assert_eq!(drive(&mut task, 8, &mut || {}), Err("CANCELLED"));
        assert!(start.elapsed() < Duration::from_millis(100));
    }

    #[test]
    fn s016_tasks_measure_their_own_ui_thread_time() {
        let mut task = Task::spawn(|| {
            let spin = Instant::now();
            while spin.elapsed() < Duration::from_millis(6) {}
            pump(|| {});
            let spin = Instant::now();
            while spin.elapsed() < Duration::from_millis(2) {}
        })
        .unwrap();
        drive(&mut task, 50, &mut || {
            std::thread::sleep(Duration::from_millis(3))
        });
        assert!(task.longest_run() >= Duration::from_millis(6));
        assert!(task.longest_run() < Duration::from_millis(9));
        // Pumps are the driver's time, not the task's.
        assert!(task.busy() >= Duration::from_millis(8));
        assert!(task.busy() < Duration::from_millis(11));
    }

    #[test]
    fn s016_offload_runs_inline_outside_a_task() {
        let caller = std::thread::current().id();
        assert_eq!(offload(|| std::thread::current().id()), caller);
    }

    #[test]
    fn s016_offload_inside_a_task_uses_a_worker_and_gives_the_thread_back() {
        let image = vec![7u8; 1024];
        let mut task = Task::spawn(move || {
            let caller = std::thread::current().id();
            // Borrows the task's data: the worker is scoped.
            let (worker, sum) = offload(|| {
                std::thread::sleep(Duration::from_millis(40));
                (
                    std::thread::current().id(),
                    image.iter().map(|b| *b as u64).sum::<u64>(),
                )
            });
            (worker != caller, sum)
        })
        .unwrap();
        let start = Instant::now();
        let first = task.poll(&Slice::new(start, Duration::from_millis(5)), &mut || {});
        assert!(matches!(first, Poll::Pending { .. }));
        assert!(
            start.elapsed() < Duration::from_millis(30),
            "{:?}",
            start.elapsed()
        );
        assert_eq!(drive(&mut task, 5, &mut || {}), (true, 7 * 1024));
        assert!(task.longest_run() < Duration::from_millis(30));
    }

    #[test]
    fn s016_a_panicking_task_propagates_and_leaves_the_thread_outside_any_task() {
        let mut task = Task::spawn(|| {
            pump(|| {});
            panic!("command bug");
        })
        .unwrap();
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            drive(&mut task, 8, &mut || {});
        }));
        assert!(caught.is_err());
        assert!(!in_task());
        let mut pumped = false;
        pump(|| pumped = true);
        assert!(pumped);
    }

    #[test]
    fn s016_dropping_a_suspended_task_unwinds_it_and_releases_its_borrows() {
        let engine = Rc::new(RefCell::new(0u32));
        let held = engine.clone();
        let mut task = Task::spawn(move || {
            let mut guard = held.borrow_mut();
            *guard += 1;
            loop {
                pump(|| {});
            }
        })
        .unwrap();
        assert!(matches!(
            task.poll(
                &Slice::new(Instant::now(), Duration::from_millis(1)),
                &mut || {}
            ),
            Poll::Pending { .. }
        ));
        assert!(
            engine.try_borrow().is_err(),
            "the running task holds the engine"
        );
        drop(task);
        assert_eq!(*engine.try_borrow().expect("released by the unwind"), 1);
        assert!(!in_task());
    }

    #[cfg(unix)]
    #[test]
    fn a_stack_walk_past_the_first_frame_stays_in_mapped_memory() {
        // What Chromium's tracer does from any frame: one far frame pointer, then a scan.
        const REACH: usize = 100_000 + 8192;
        let mut task = Task::spawn(|| ()).expect("task stack");
        let (limit, base) = task.stack_range;
        assert!(base - limit >= TASK_STACK_BYTES);
        for address in (base..base + REACH).step_by(8) {
            // SAFETY: the margin above the base is mapped, readable and unused.
            assert_eq!(
                unsafe { std::ptr::read_volatile(address as *const usize) },
                0
            );
        }
        drive(&mut task, 8, &mut || {});
    }

    #[test]
    fn s042b_on_thread_stack_runs_off_the_task_stack_and_returns() {
        // Chromium walks frame pointers up to the thread's stack bounds (crash keys on
        // profile creation): such calls must not run on the coroutine's own stack.
        fn stack_addr() -> usize {
            let marker = 0u8;
            std::hint::black_box(&marker as *const u8 as usize)
        }
        let outside = stack_addr();
        let mut task = Task::spawn(move || {
            let inside = stack_addr();
            let (on_thread, nested_in_task) = on_thread_stack(|| (stack_addr(), in_task()));
            assert!(in_task(), "the task context comes back afterwards");
            (inside, on_thread, nested_in_task)
        })
        .expect("task stack");
        // Compare with the coroutine stack's real bounds: how far apart the two stacks
        // are mapped depends on the system (CI placed them closer than one task stack).
        let (limit, base) = task.stack_range;
        let on_task_stack = |a: usize| (limit..base).contains(&a);
        let (inside, on_thread, nested_in_task) = drive(&mut task, 8, &mut || {});
        assert!(on_task_stack(inside), "the task runs on its own stack");
        assert!(
            !on_task_stack(outside),
            "the test thread is not on the task stack"
        );
        assert!(
            !on_task_stack(on_thread),
            "the closure runs on the thread's stack"
        );
        assert!(
            !nested_in_task,
            "code on the thread stack is outside the task"
        );
        assert_eq!(on_thread_stack(|| 7), 7, "outside a task it runs inline");
    }
}
