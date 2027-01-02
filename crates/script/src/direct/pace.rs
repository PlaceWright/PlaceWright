//! Finds out that a script has run too long where no other thread can look, as in a browser.
//!
//! Luau calls its interrupt at every turn of a loop and every call. `mlua`'s goes through all
//! that makes it safe to run anything there, which costs a script a sixth of its time. The
//! one here only counts, reads the clock now and then, and calls for `mlua`'s once the time
//! is up. It also stops a thread at the end of the host's turn: see `runtime/turns.rs`.

use std::cell::{Cell, RefCell};
use std::ffi::c_int;
use std::rc::Rc;

use mlua::{ffi, InterruptHandle, Lua, Table, Thread};

/// How many times Luau asks between two readings of the clock.
const TURNS: u32 = 1024;

/// When the script code that runs now is to be stopped, and by what.
pub(crate) struct Until {
    pub(crate) clock: Rc<dyn Fn() -> f64>,
    pub(crate) time: f64,
    pub(crate) stop: InterruptHandle,
}

/// What is stopped part way once a time has come. Threads are told by their addresses.
#[derive(Clone, Copy)]
struct Stop {
    /// The one the host resumed.
    first: usize,
    /// The one that runs: the same, or one that it resumed with `coroutine.resume`, itself
    /// or through others.
    now: usize,
    time: f64,
}

thread_local! {
    /// None while what runs may not be stopped.
    static STOP: Cell<Option<Stop>> = const { Cell::new(None) };
    static STOPPED: Cell<bool> = const { Cell::new(false) };
    /// Set where a thread that was just spawned left something for the next turn, up to
    /// where the one that spawned it is stopped too.
    static HOLDS: Cell<bool> = const { Cell::new(false) };
    /// The threads that wait for the one that was last stopped, from the one that resumed it.
    static WAITERS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    static LEFT: Cell<u32> = const { Cell::new(TURNS) };
    /// Of the runtime whose code runs on this thread. One that runs inside a host function
    /// of another's puts back what it found.
    static UNTIL: RefCell<Option<Until>> = const { RefCell::new(None) };
}

/// Where one Lua state keeps its interrupt.
pub(crate) struct Pacer(*mut Option<ffi::lua_InterruptFunction>);

impl Pacer {
    pub(crate) fn new(lua: &Lua) -> mlua::Result<Pacer> {
        let mut slot = std::ptr::null_mut();
        // SAFETY: the callbacks are the state's own and stay in their place while it lives.
        unsafe {
            lua.exec_raw::<()>((), |state| {
                slot = &raw mut (*ffi::lua_callbacks(state)).interrupt;
            })?;
        }
        Ok(Pacer(slot))
    }

    /// Script code is about to run, until then or for as long as it likes. Gives what was so
    /// before, for [`end`]. The state lives, since it is about to run, and no other thread
    /// interrupts it.
    pub(crate) fn begin(&self, until: Option<Until>) -> Option<Until> {
        self.put(until.as_ref().map(|_| count as ffi::lua_InterruptFunction));
        UNTIL.with(|now| now.replace(until))
    }

    /// Counts no more: another thread interrupts from now on. The state lives.
    pub(crate) fn leave(&self) {
        self.put(None);
    }

    fn put(&self, interrupt: Option<ffi::lua_InterruptFunction>) {
        // SAFETY: the state lives and only this thread writes here, as both callers say.
        unsafe { self.0.write(interrupt) }
    }
}

/// What ran has ended.
pub(crate) fn end(before: Option<Until>) {
    UNTIL.with(|now| now.replace(before));
}

/// Runs a thread, which is stopped part way if a time comes that it `stops_at`. Returns
/// whether it was.
pub(crate) fn stopping<R>(
    thread: &Thread,
    stops_at: Option<f64>,
    run: impl FnOnce() -> R,
) -> (R, bool) {
    let first = thread.to_pointer() as usize;
    let before = STOP.replace(stops_at.map(|time| Stop {
        first,
        now: first,
        time,
    }));
    let result = run();
    STOP.set(before);
    (result, STOPPED.take())
}

/// Whether the thread at this address, which could yield where it is, may be stopped there
/// now. If so it is taken for stopped, and has to yield with nothing.
pub(crate) fn stops(thread: usize) -> bool {
    let may = STOP.get().is_some_and(|stop| stop.now == thread);
    if may {
        WAITERS.with_borrow_mut(Vec::clear);
        STOPPED.set(true);
    }
    may
}

/// The threads that wait for the one that was last stopped so.
pub(crate) fn waiters() -> Vec<usize> {
    WAITERS.with_borrow(Vec::clone)
}

/// Lets the thread that runs go on to where it waits. A module that it requires was stopped,
/// and one thread is stopped at a time.
pub(crate) fn go_on() {
    STOP.set(None);
}

/// Whether the thread that runs may wait where it is now, with nobody noticing: it is the
/// one the host resumed, and is in no call that it could not yield from.
pub(crate) fn may_stop(lua: &Lua) -> bool {
    let Some(Stop { first, .. }) = STOP.get() else {
        return false;
    };
    if lua.current_thread().to_pointer() as usize != first {
        return false;
    }
    // SAFETY: the address of a thread is that of its state, and this one runs, so it lives.
    // `mlua` would ask from inside a protected call, where no thread may yield.
    unsafe { ffi::lua_isyieldable(first as *mut ffi::lua_State) != 0 }
}

/// Whether the thread that runs may be stopped where it is now, in a call it could yield
/// from.
pub(crate) fn may_hold(lua: &Lua) -> bool {
    let now = lua.current_thread().to_pointer() as usize;
    // SAFETY: as in `may_stop`.
    STOP.get().is_some_and(|stop| stop.now == now)
        && unsafe { ffi::lua_isyieldable(now as *mut ffi::lua_State) != 0 }
}

/// Has the thread that runs stopped as it comes back from the call it is in, for which it
/// [`may_hold`].
pub(crate) fn hold() {
    HOLDS.set(true);
}

/// Adds the two functions with which `coroutine.resume` lets the thread it resumes be
/// stopped too. The one that resumed it then stops as well, and so on up to the host's; in
/// the next turn each resumes the one below it again.
///
/// `enter(thread)` is called before and `leave(thread)` after. `leave` gives `false`, or
/// nothing if the thread was stopped and is to be resumed again.
///
/// A third, `held()`, stops the thread that calls it if it is to be [held](hold).
pub(crate) fn register(lua: &Lua, raw: &Table) -> mlua::Result<()> {
    let functions: [(_, _, ffi::lua_CFunction); 3] = [
        ("enter", c"enter", enter),
        ("leave", c"leave", leave),
        ("held", c"held", held),
    ];
    for (name, debug_name, function) in functions {
        // SAFETY: it pushes one function, for which `exec_raw` leaves room.
        let made: mlua::Function = unsafe {
            lua.exec_raw((), |state| {
                ffi::lua_pushcclosurek(state, function, debug_name.as_ptr(), 0, None);
            })?
        };
        raw.raw_set(name, made)?;
    }
    Ok(())
}

unsafe extern "C-unwind" fn held(state: *mut ffi::lua_State) -> c_int {
    if !HOLDS.take() {
        return 0;
    }
    STOPPED.set(true);
    // SAFETY: it was asked whether it could yield in the call just before, made from the
    // same place.
    unsafe { ffi::lua_yield(state, 0) }
}

unsafe extern "C-unwind" fn enter(state: *mut ffi::lua_State) -> c_int {
    // SAFETY: the state is the one that calls this. What is no thread reads as null.
    let (thread, may) = unsafe {
        let thread = ffi::lua_tothread(state, 1);
        (thread, ffi::lua_isyieldable(state) != 0)
    };
    if let Some(stop) = STOP.get() {
        if may && !thread.is_null() && stop.now == state as usize {
            STOP.set(Some(Stop {
                now: thread as usize,
                ..stop
            }));
        }
    }
    0
}

unsafe extern "C-unwind" fn leave(state: *mut ffi::lua_State) -> c_int {
    if STOPPED.get() {
        WAITERS.with_borrow_mut(|waiters| waiters.push(state as usize));
        // SAFETY: only a thread that was entered is stopped, so this one could yield then,
        // and it is in the same call now. Resumed with nothing, it gives nothing.
        return unsafe { ffi::lua_yield(state, 0) };
    }
    // SAFETY: as in `enter`; there is room for one value.
    let thread = unsafe {
        let thread = ffi::lua_tothread(state, 1);
        ffi::lua_pushboolean(state, 0);
        thread
    };
    if let Some(stop) = STOP.get() {
        if stop.now == thread as usize {
            STOP.set(Some(Stop {
                now: state as usize,
                ..stop
            }));
        }
    }
    1
}

unsafe extern "C-unwind" fn count(state: *mut ffi::lua_State, gc: c_int) {
    if gc >= 0 {
        return;
    }
    let left = LEFT.get();
    if left > 1 {
        LEFT.set(left - 1);
        return;
    }
    LEFT.set(TURNS);
    UNTIL.with_borrow(|until| {
        if let Some(until) = until {
            if (until.clock)() >= until.time {
                // `mlua`'s takes this one's place, and runs at the next turn.
                until.stop.arm();
            }
            let stops = STOP.get();
            let due = |stop: Stop| state as usize == stop.now && (until.clock)() >= stop.time;
            // SAFETY: the state is the one that runs, and it is asked first whether it may
            // yield. Luau then leaves it before its next instruction, and goes on there when
            // it is resumed with nothing.
            if stops.is_some_and(due) && unsafe { ffi::lua_isyieldable(state) } != 0 {
                STOPPED.set(true);
                unsafe { ffi::lua_yield(state, 0) };
            }
        }
    });
}
