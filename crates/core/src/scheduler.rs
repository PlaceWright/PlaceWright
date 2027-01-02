//! The task scheduler. See `.claude/docs/design/scheduler-and-luau.md`, "The task scheduler".
//!
//! [`Scheduler<T>`] orders work; it does not know what a task is and never runs one.
//! `T` is an opaque task handle owned by the host (the script crate uses Luau
//! threads). The scheduler hands tasks back when they are due and the host resumes
//! them. Because a resumed task may schedule more work, the host must hold no
//! borrow of the scheduler while it resumes; every method here returns at once.
//!
//! Time is simulated: only [`Scheduler::begin_step`] advances it.
//!
//! `spawn` is not here on purpose. A spawned task runs at once, before `spawn`
//! returns to its caller, so the host resumes it directly and the scheduler has
//! nothing to order. If that task then waits, the host calls [`Scheduler::wait`].
//!
//! One step has five phases. [`run_step`] drives all five through a
//! [`StepHost`]; a host that needs finer control calls the phase methods itself:
//!
//! 1. [`Scheduler::begin_step`] advances time and collects the due tasks.
//! 2. [`Scheduler::next_due`] until `None`: resume each.
//! 3. A resumption point: [`Scheduler::begin_resumption_point`], then
//!    [`Scheduler::next_deferred`] and the host's own signal flush until both are
//!    empty, then [`Scheduler::end_resumption_point`].
//! 4. The host fires its per-step signals.
//! 5. A second resumption point, as in 3.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt;

/// How deep a chain of deferrals may go in one resumption point by default.
pub const DEFAULT_DEFER_LIMIT: u32 = 80;

/// Slack, in seconds, when comparing the time with a deadline. It absorbs
/// floating-point error so that 60 steps of 1/60 make a 1-second wait due on the
/// 60th step.
const DEADLINE_SLACK: f64 = 1e-9;

/// Identifies one scheduled task, for [`Scheduler::cancel`]. Never reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TaskHandle(u64);

/// Whether a due task was scheduled by `wait` or by `delay`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DueKind {
    /// Scheduled by [`Scheduler::wait`]: the host resumes it with the time waited.
    Wait,
    /// Scheduled by [`Scheduler::delay`]: the host starts it.
    Delay,
}

/// A waiting task that has become due.
#[derive(Debug, PartialEq)]
pub struct Due<T> {
    /// The handle the task was scheduled under.
    pub handle: TaskHandle,
    /// The task itself, handed back to the host.
    pub task: T,
    /// How it was scheduled.
    pub kind: DueKind,
    /// Simulated seconds from the scheduling call to this step: never less than was asked
    /// for, whatever the sum of the steps rounds to.
    pub waited: f64,
}

/// A deferred task whose turn has come.
#[derive(Debug, PartialEq)]
pub struct Deferred<T> {
    /// The handle the task was scheduled under.
    pub handle: TaskHandle,
    /// The task itself, handed back to the host.
    pub task: T,
}

/// A resumption point went deeper than the limit: deferred tasks kept deferring
/// more tasks. The remaining tasks stay queued for the next resumption point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeferLimitExceeded {
    /// The limit that was exceeded.
    pub limit: u32,
    /// How many deferred tasks are still queued.
    pub remaining: usize,
}

impl fmt::Display for DeferLimitExceeded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "deferred tasks exceeded the depth limit of {} in one resumption point; {} left queued",
            self.limit, self.remaining
        )
    }
}

impl std::error::Error for DeferLimitExceeded {}

struct Waiting<T> {
    handle: TaskHandle,
    task: T,
    kind: DueKind,
    scheduled_at: f64,
    /// What was asked for.
    seconds: f64,
    deadline: f64,
}

struct DeferredEntry<T> {
    handle: TaskHandle,
    task: T,
    /// 0 for a task deferred outside a resumption point; otherwise one more than
    /// the depth of the deferred task that was running when it was deferred.
    depth: u32,
}

/// Orders waiting and deferred tasks in simulated time. Single-threaded.
pub struct Scheduler<T> {
    time: f64,
    /// Compensation term of the Kahan sum that accumulates `time`.
    time_error: f64,
    steps: u64,
    next_handle: u64,
    /// In scheduling order.
    waiting: Vec<Waiting<T>>,
    /// Due tasks of the current step that the host has not taken yet.
    ready: VecDeque<Due<T>>,
    deferred: VecDeque<DeferredEntry<T>>,
    /// The depth given to a task deferred now.
    defer_depth: u32,
    defer_limit: u32,
    /// The rounds of signals a resumption point had had when the host held it.
    held: Option<u32>,
}

impl<T> Default for Scheduler<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Scheduler<T> {
    /// An empty scheduler at time zero with [`DEFAULT_DEFER_LIMIT`].
    pub fn new() -> Self {
        Self {
            time: 0.0,
            time_error: 0.0,
            steps: 0,
            next_handle: 0,
            waiting: Vec::new(),
            ready: VecDeque::new(),
            deferred: VecDeque::new(),
            defer_depth: 0,
            defer_limit: DEFAULT_DEFER_LIMIT,
            held: None,
        }
    }

    /// Simulated seconds since the scheduler was made.
    pub fn time(&self) -> f64 {
        self.time
    }

    /// How many steps have begun.
    pub fn step_count(&self) -> u64 {
        self.steps
    }

    /// The deferral depth limit of one resumption point.
    pub fn defer_limit(&self) -> u32 {
        self.defer_limit
    }

    /// Sets the deferral depth limit of one resumption point.
    pub fn set_defer_limit(&mut self, limit: u32) {
        self.defer_limit = limit;
    }

    /// How many tasks are waiting for a deadline, including due ones not yet taken.
    pub fn waiting_len(&self) -> usize {
        self.waiting.len() + self.ready.len()
    }

    /// How many tasks are in the deferred queue.
    pub fn deferred_len(&self) -> usize {
        self.deferred.len()
    }

    /// True when nothing at all is scheduled.
    pub fn is_idle(&self) -> bool {
        self.waiting.is_empty() && self.ready.is_empty() && self.deferred.is_empty()
    }

    fn new_handle(&mut self) -> TaskHandle {
        let handle = TaskHandle(self.next_handle);
        self.next_handle += 1;
        handle
    }

    fn schedule(&mut self, seconds: f64, task: T, kind: DueKind) -> TaskHandle {
        let handle = self.new_handle();
        // Negative and NaN become zero. Infinity stays: such a task is never due.
        let seconds = if seconds > 0.0 { seconds } else { 0.0 };
        self.waiting.push(Waiting {
            handle,
            task,
            kind,
            scheduled_at: self.time,
            seconds,
            deadline: self.time + seconds,
        });
        handle
    }

    /// Schedules a suspended task to be resumed at the first step whose time is at
    /// or after now plus `seconds`. Negative or NaN `seconds` count as zero, and
    /// zero still waits for the next step.
    pub fn wait(&mut self, seconds: f64, task: T) -> TaskHandle {
        self.schedule(seconds, task, DueKind::Wait)
    }

    /// Schedules a task to start after `seconds`, with the same timing rules as
    /// [`Scheduler::wait`].
    pub fn delay(&mut self, seconds: f64, task: T) -> TaskHandle {
        self.schedule(seconds, task, DueKind::Delay)
    }

    /// Queues a task for the next resumption point. Inside a resumption point that
    /// is the current one.
    pub fn defer(&mut self, task: T) -> TaskHandle {
        let handle = self.new_handle();
        self.deferred.push_back(DeferredEntry {
            handle,
            task,
            depth: self.defer_depth,
        });
        handle
    }

    /// Removes a task that is still queued and returns it. Returns `None` if the
    /// task was already handed to the host, already cancelled, or never existed.
    pub fn cancel(&mut self, handle: TaskHandle) -> Option<T> {
        if let Some(i) = self.waiting.iter().position(|w| w.handle == handle) {
            return Some(self.waiting.remove(i).task);
        }
        if let Some(i) = self.ready.iter().position(|d| d.handle == handle) {
            return self.ready.remove(i).map(|d| d.task);
        }
        if let Some(i) = self.deferred.iter().position(|d| d.handle == handle) {
            return self.deferred.remove(i).map(|d| d.task);
        }
        None
    }

    /// Phase 1 of a step: advances time by `dt` and collects every waiting task
    /// that is now due, in scheduling order. Returns how many became due; take them
    /// with [`Scheduler::next_due`]. A task scheduled after this call is never part
    /// of this step's due tasks. Negative, NaN or infinite `dt` counts as zero.
    pub fn begin_step(&mut self, dt: f64) -> usize {
        self.begin_steps(dt, 1)
    }

    /// As [`begin_step`](Self::begin_step), for a step that stands for `steps` of them.
    pub fn begin_steps(&mut self, dt: f64, steps: u32) -> usize {
        let dt = sanitize_dt(dt);
        // Kahan summation, so that many small steps do not drift.
        let y = dt - self.time_error;
        let t = self.time + y;
        self.time_error = (t - self.time) - y;
        self.time = t;
        self.steps += u64::from(steps);
        self.defer_depth = 0;

        let now = self.time;
        let mut due = 0;
        let mut still_waiting = Vec::with_capacity(self.waiting.len());
        for w in self.waiting.drain(..) {
            if now + DEADLINE_SLACK >= w.deadline {
                due += 1;
                self.ready.push_back(Due {
                    handle: w.handle,
                    task: w.task,
                    kind: w.kind,
                    waited: (now - w.scheduled_at).max(w.seconds),
                });
            } else {
                still_waiting.push(w);
            }
        }
        self.waiting = still_waiting;
        due
    }

    /// Whether a moment has come, by the rule that makes a waiting task due: something
    /// timed to end at `deadline` ends in the step a wait until then does.
    pub fn has_reached(&self, deadline: f64) -> bool {
        self.time + DEADLINE_SLACK >= deadline
    }

    /// Phase 2 of a step: the next due task, or `None` when all have been taken.
    pub fn next_due(&mut self) -> Option<Due<T>> {
        self.ready.pop_front()
    }

    /// Starts a resumption point (phases 3 and 5). Every task already in the
    /// deferred queue counts as depth zero again.
    pub fn begin_resumption_point(&mut self) {
        self.defer_depth = 0;
        for entry in &mut self.deferred {
            entry.depth = 0;
        }
    }

    /// The next deferred task, or `Ok(None)` when the queue is empty. A task
    /// deferred while the returned one runs is one level deeper, so a chain runs as
    /// many tasks as the limit; when the next task is at the limit this returns an
    /// error and leaves the queue as it is for the next resumption point.
    pub fn next_deferred(&mut self) -> Result<Option<Deferred<T>>, DeferLimitExceeded> {
        let Some(front) = self.deferred.front() else {
            return Ok(None);
        };
        if front.depth >= self.defer_limit {
            return Err(DeferLimitExceeded {
                limit: self.defer_limit,
                remaining: self.deferred.len(),
            });
        }
        self.defer_depth = front.depth.saturating_add(1);
        Ok(self.deferred.pop_front().map(|entry| Deferred {
            handle: entry.handle,
            task: entry.task,
        }))
    }

    /// Ends a resumption point: tasks deferred from now on are at depth zero.
    pub fn end_resumption_point(&mut self) {
        self.defer_depth = 0;
    }
}

fn sanitize_dt(dt: f64) -> f64 {
    if dt.is_finite() && dt > 0.0 {
        dt
    } else {
        0.0
    }
}

/// What the host does during a step driven by [`run_step`]. No method receives
/// the scheduler: the host reaches it through its own shared reference, and
/// [`run_step`] holds no borrow while a method runs.
pub trait StepHost<T> {
    /// The time has moved on, and no task has been resumed yet. For what changes with
    /// time alone, so that a task that is due finds it as it is now.
    fn time_advanced(&mut self) {}
    /// Resumes a waiting task that is due.
    fn resume_due(&mut self, due: Due<T>);
    /// Resumes a deferred task.
    fn resume_deferred(&mut self, deferred: Deferred<T>);
    /// Whether nothing more is to run for now. A resumption point is then left where it is,
    /// and the next one goes on with it, up to the same limits.
    fn is_held(&mut self) -> bool {
        false
    }
    /// Flushes deferred signals. Returns true if any listener ran.
    fn flush_signals(&mut self) -> bool;
    /// Drops the signals still queued, because listeners kept firing more for as
    /// many rounds as the limit. Returns true if any were queued.
    fn drop_signals(&mut self) -> bool;
    /// Fires the per-step signals with the step's `dt`.
    fn fire_step_signals(&mut self, dt: f64);
}

/// What one [`run_step`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StepReport {
    /// Waiting tasks resumed in phase 2.
    pub due_resumed: usize,
    /// Deferred tasks resumed in phases 3 and 5 together.
    pub deferred_resumed: usize,
    /// Set if a resumption point was cut short by the deferral limit. The step
    /// still ran every phase; the work left over stays queued.
    pub limit_exceeded: Option<DeferLimitExceeded>,
}

/// Runs one whole step, all five phases in order, calling `host` to do the work.
/// The `dt` given to [`StepHost::fire_step_signals`] is the one actually applied
/// (zero for a negative, NaN or infinite input).
pub fn run_step<T, H: StepHost<T>>(
    scheduler: &RefCell<Scheduler<T>>,
    host: &mut H,
    dt: f64,
) -> StepReport {
    let mut report = open_step(scheduler, host, dt, 1);
    host.fire_step_signals(sanitize_dt(dt));
    run_resumption_point(scheduler, host, &mut report);
    report
}

/// The first three phases of a step of `dt` seconds that is to be counted as `parts`
/// steps. A host whose step has work between its signals calls this, does its fourth
/// phase itself, and ends with a [`run_resumption_point`] given the same report.
pub fn open_step<T, H: StepHost<T>>(
    scheduler: &RefCell<Scheduler<T>>,
    host: &mut H,
    dt: f64,
    parts: u32,
) -> StepReport {
    let mut report = StepReport::default();
    scheduler.borrow_mut().begin_steps(dt, parts);
    host.time_advanced();
    loop {
        let next = scheduler.borrow_mut().next_due();
        let Some(due) = next else { break };
        report.due_resumed += 1;
        host.resume_due(due);
    }
    run_resumption_point(scheduler, host, &mut report);
    report
}

/// Runs one resumption point: drains the deferred queue and flushes the host's
/// signals until both are empty, or until the deferral limit stops it. Signals are
/// flushed for at most as many rounds as the limit; what is queued then is dropped. [`run_step`]
/// calls this twice; a host may also call it after starting scripts.
pub fn run_resumption_point<T, H: StepHost<T>>(
    scheduler: &RefCell<Scheduler<T>>,
    host: &mut H,
    report: &mut StepReport,
) {
    if host.is_held() {
        return;
    }
    let held = scheduler.borrow_mut().held.take();
    if held.is_none() {
        scheduler.borrow_mut().begin_resumption_point();
    }
    let limit = scheduler.borrow().defer_limit();
    let mut rounds = held.unwrap_or(0);
    loop {
        loop {
            if host.is_held() {
                scheduler.borrow_mut().held = Some(rounds);
                return;
            }
            let next = scheduler.borrow_mut().next_deferred();
            match next {
                Ok(Some(deferred)) => {
                    report.deferred_resumed += 1;
                    host.resume_deferred(deferred);
                }
                Ok(None) => break,
                Err(error) => {
                    report.limit_exceeded.get_or_insert(error);
                    scheduler.borrow_mut().end_resumption_point();
                    return;
                }
            }
        }
        // Signals that keep firing without deferring a task are bounded here.
        if rounds >= limit {
            if host.drop_signals() {
                report.limit_exceeded.get_or_insert(DeferLimitExceeded {
                    limit,
                    remaining: 0,
                });
            }
            break;
        }
        let flushed = host.flush_signals();
        if !flushed && scheduler.borrow().deferred_len() == 0 {
            break;
        }
        rounds = rounds.saturating_add(1);
    }
    scheduler.borrow_mut().end_resumption_point();
}
