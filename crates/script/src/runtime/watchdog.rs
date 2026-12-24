//! How deep script code may nest on the native stack, and how long it may run without
//! yielding.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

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

/// How many interrupts pass between two readings of the host's clock.
const CLOCK_INTERVAL: u32 = 64;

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
    interrupts: Cell<u32>,
    /// The message and traceback of the latest stop, until it is reported.
    pub(super) trace: RefCell<Option<String>>,
}

impl Watchdog {
    pub(super) fn new() -> Self {
        Watchdog {
            clock: RefCell::new(None),
            limit: Cell::new(DEFAULT_SCRIPT_TIMEOUT),
            started: Cell::new(None),
            expired: Cell::new(false),
            interrupts: Cell::new(0),
            trace: RefCell::new(None),
        }
    }

    pub(super) fn now(&self) -> Option<f64> {
        let clock = self.clock.borrow().clone()?;
        Some(clock())
    }

    fn begin(&self) {
        self.trace.take();
        self.expired.set(false);
        self.interrupts.set(0);
        let limited = self.limit.get() > 0.0;
        self.started.set(if limited { self.now() } else { None });
    }

    fn end(&self) {
        self.started.set(None);
        self.expired.set(false);
    }

    /// Whether the current run is over the limit. Luau calls this very often, so
    /// the clock is read only now and then.
    pub(super) fn is_over(&self) -> bool {
        let Some(started) = self.started.get() else {
            return false;
        };
        if self.expired.get() {
            return true;
        }
        let count = self.interrupts.get().wrapping_add(1);
        self.interrupts.set(count);
        if !count.is_multiple_of(CLOCK_INTERVAL) {
            return false;
        }
        let over = self
            .now()
            .is_some_and(|now| now - started >= self.limit.get());
        self.expired.set(over);
        over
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

    /// Sets how many seconds script code may run without yielding. Zero, a negative
    /// number or NaN means no limit. The time is counted from the moment the host
    /// resumes a thread until control is back with the host, so a thread that
    /// another thread starts or resumes shares that thread's time.
    pub fn set_script_timeout(&self, seconds: f64) {
        self.shared.watchdog.limit.set(seconds);
    }
}
