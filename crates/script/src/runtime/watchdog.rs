//! How deep script code may nest on the native stack, and how long it may run without
//! yielding.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mlua::InterruptHandle;

use crate::direct::pace::{self, Pacer, Until};
use crate::runtime::output::clean_traceback;
use crate::runtime::{Runtime, Shared};

/// How deep the runtime may nest on the native stack: a thread that resumes a thread,
/// a module that requires a module, a listener that runs inside a property set. Each
/// level costs up to about 30 kB of stack in an unoptimised build, so the limit is
/// kept well under what a 1 MB stack holds.
const NATIVE_DEPTH_LIMIT: u32 = 24;

/// Seconds script code may run without yielding, unless the host sets another limit.
pub const DEFAULT_SCRIPT_TIMEOUT: f64 = 10.0;

/// What a thread that ran past the limit is stopped with.
pub(super) const TIMEOUT_MESSAGE: &str = "Script timeout: exhausted allowed execution time";

/// Holds one level of native nesting; see [`Shared::enter`].
pub(crate) struct Nested<'a>(&'a Shared);

impl Drop for Nested<'_> {
    fn drop(&mut self) {
        let depth = self.0.native_depth.get().saturating_sub(1);
        self.0.native_depth.set(depth);
        if depth == 0 {
            self.0.watchdog.end();
        }
    }
}

/// Times one continuous run of script code: from the host resuming a thread until
/// control is back with the host. The clock is the host's; this crate has none.
pub(super) struct Watchdog {
    clock: RefCell<Option<Rc<dyn Fn() -> f64>>>,
    limit: Cell<f64>,
    /// The clock's reading when the current run began, if one is being timed.
    started: Cell<Option<f64>>,
    /// Set once the current run is over the limit. From then on every check fails,
    /// so a script that catches the error is stopped again at once.
    expired: Cell<bool>,
    /// How long the thread that runs next has run before it was stopped, in seconds: that
    /// counts too.
    carried: Cell<f64>,
    /// What makes Luau interrupt, and whether the host does that now and then. Where it
    /// does not, the pacer does so once the time is up.
    interrupts: RefCell<Option<(InterruptHandle, Pacer)>>,
    paced: Cell<bool>,
    /// What the pacer was at before the current run, in another runtime.
    before: Cell<Option<Until>>,
    /// The message and traceback of the latest stop, until it is reported.
    pub(super) trace: RefCell<Option<String>>,
    /// Where the latest run over the limit was when it was first stopped.
    stopped: RefCell<Option<String>>,
}

impl Watchdog {
    pub(super) fn new() -> Self {
        Watchdog {
            clock: RefCell::new(None),
            limit: Cell::new(DEFAULT_SCRIPT_TIMEOUT),
            started: Cell::new(None),
            expired: Cell::new(false),
            carried: Cell::new(0.0),
            interrupts: RefCell::new(None),
            paced: Cell::new(false),
            before: Cell::new(None),
            trace: RefCell::new(None),
            stopped: RefCell::new(None),
        }
    }

    pub(super) fn now(&self) -> Option<f64> {
        let clock = self.clock.borrow().clone()?;
        Some(clock())
    }

    fn begin(&self) {
        self.trace.take();
        self.expired.set(false);
        let limited = self.limit.get() > 0.0;
        let carried = self.carried.take();
        let started = self.now().filter(|_| limited);
        self.started.set(started.map(|started| started - carried));
        if self.paced.get() {
            return;
        }
        if let Some((stop, pacer)) = &*self.interrupts.borrow() {
            let clock = self.clock.borrow().clone();
            let until = clock.zip(self.started.get()).map(|(clock, started)| Until {
                clock,
                time: started + self.limit.get(),
                stop: stop.clone(),
            });
            self.before.set(pacer.begin(until));
        }
    }

    fn end(&self) {
        self.started.set(None);
        self.expired.set(false);
        if !self.paced.get() {
            pace::end(self.before.take());
        }
    }

    /// Has the next run counted as so many seconds longer.
    pub(super) fn carry(&self, seconds: f64) {
        self.carried.set(seconds);
    }

    /// How long the current run has gone on, in seconds.
    pub(super) fn ran(&self) -> f64 {
        let started = self.started.get().zip(self.now());
        started.map_or(0.0, |(started, now)| now - started)
    }

    /// Keeps where a script is stopped. `again` is whether the run was stopped before, as
    /// each thread is that catches the error of one it waits for.
    pub(super) fn stop(&self, trace: Option<String>, again: bool) {
        if !again {
            self.stopped.replace(trace.clone());
        }
        self.trace.replace(trace);
    }

    pub(super) fn is_expired(&self) -> bool {
        self.expired.get()
    }

    /// What an interrupt finds: whether the run is over the limit.
    pub(super) fn interrupt(&self) -> bool {
        if !self.expired.get() {
            // The pacer interrupts only when the time is up.
            let over = !self.paced.get()
                || self.started.get().is_some_and(|started| {
                    self.now()
                        .is_some_and(|now| now - started >= self.limit.get())
                });
            self.expired.set(over);
        }
        let over = self.expired.get();
        if over {
            // The next turn of a loop or call is stopped too.
            if let Some((stop, _)) = &*self.interrupts.borrow() {
                stop.arm();
            }
        }
        over
    }

    /// Takes what makes Luau interrupt.
    pub(super) fn watch(&self, interrupts: InterruptHandle, pacer: Pacer) {
        *self.interrupts.borrow_mut() = Some((interrupts, pacer));
    }
}

/// Has what a runtime's scripts are doing looked at: see [`Runtime::pulse`].
pub struct Pulse(InterruptHandle);

impl Pulse {
    /// Has it looked at once, as soon as a script runs. `false` once the runtime is gone.
    pub fn beat(&self) -> bool {
        self.0.arm()
    }
}

impl Shared {
    /// Takes one level of native nesting before script code is run from host code,
    /// or gives `None` if that would go too deep. The level is given back when the
    /// result is dropped.
    pub(crate) fn enter(&self) -> Option<Nested<'_>> {
        let depth = self.native_depth.get();
        if depth >= NATIVE_DEPTH_LIMIT {
            return None;
        }
        if depth == 0 {
            self.watchdog.begin();
        }
        self.native_depth.set(depth + 1);
        Some(Nested(self))
    }
}

impl Runtime {
    /// Gives the runtime a clock, in seconds from any fixed moment, and so turns on
    /// the script timeout: script code that runs for longer than the limit without
    /// yielding is stopped with an error. Without a clock there is no limit. The
    /// limit is [`DEFAULT_SCRIPT_TIMEOUT`] until
    /// [`set_script_timeout`](Self::set_script_timeout) changes it.
    pub fn set_clock(&self, clock: impl Fn() -> f64 + 'static) {
        *self.shared.watchdog.clock.borrow_mut() = Some(Rc::new(clock));
    }

    /// What the host beats every few milliseconds, from any thread, to have it seen whether a
    /// script has run too long. Once this is taken, scripts are looked at only then. Until
    /// it is, every turn of a loop and every call is counted and the clock read now and then,
    /// which costs a tight loop some of its time.
    pub fn pulse(&self) -> Option<Pulse> {
        let watchdog = &self.shared.watchdog;
        let interrupts = watchdog.interrupts.borrow();
        let (handle, pacer) = interrupts.as_ref()?;
        if !watchdog.paced.replace(true) {
            pacer.leave();
        }
        Some(Pulse(handle.clone()))
    }

    /// Sets how many seconds script code may run without yielding. Zero, a negative
    /// number or NaN means no limit. The time is counted from the moment the host
    /// resumes a thread until control is back with the host, so a thread that
    /// another thread starts or resumes shares that thread's time.
    pub fn set_script_timeout(&self, seconds: f64) {
        self.shared.watchdog.limit.set(seconds);
    }

    /// Where the script was that last ran for too long: the message with its traceback. What
    /// is reported of it may be from a thread that waited for that one, such as a promise's.
    pub fn last_stop(&self) -> Option<String> {
        let stopped = self.shared.watchdog.stopped.borrow();
        stopped.as_deref().map(clean_traceback)
    }
}
