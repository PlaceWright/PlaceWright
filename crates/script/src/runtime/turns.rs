//! Script code a host cannot wait for, done over several of its frames.
//!
//! A browser runs a game's scripts on the page's own thread, slower than a processor does,
//! and a page that is held for long answers nobody. So the host gives scripts a
//! [turn](Runtime::begin_turn) in each frame. Where it ends, the thread that runs is stopped
//! where it is, and whatever else was to run waits behind it, in order. Until the host has
//! had all of that done, which [`begin_turn`](Runtime::begin_turn) tells it, it runs no
//! step, takes nothing from the server and draws nothing: to the scripts it is one long
//! frame, and none of them sees what another has half done.
//!
//! Only a thread the host itself resumed is stopped, one that such a thread resumed with
//! `coroutine.resume` or `task.spawn`, with all that wait for it, and a module that the host's own thread
//! requires, whose askers then wait as for a module that yields. One that a host function
//! calls has somebody in the middle of a call waiting for it, so it goes on past the end of
//! the turn, up to its own end.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use mlua::{Lua, Thread};

use crate::direct::pace;
use crate::runtime::watchdog::Nested;
use crate::runtime::{Runtime, Shared};

/// Who resumes a thread, which decides whether it may be stopped part way.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum By {
    /// The host, or a function of it that a script called, and nobody waits for the end.
    Host,
    /// A script that requires the module the thread runs.
    Asker,
    /// A script that spawns it, and goes on once it has ended or waits.
    Spawner,
    /// Host code that needs what the thread returns.
    Caller,
}

/// Something that is to run once the turns before have been done.
type Waiting = Box<dyn FnOnce(&Rc<Shared>, &Lua)>;

#[derive(Default)]
pub(crate) struct Turns {
    /// When the turn ends, on the host's clock. None where the host gives none, and scripts
    /// run for as long as they take.
    until: Cell<Option<f64>>,
    /// Set from the end of a turn until all that it left has been done.
    behind: Cell<bool>,
    /// The thread that was stopped, and how long it had run by then, in seconds.
    stopped: RefCell<Option<(Thread, f64)>>,
    /// Those that spawned it, or spawned one that did. Each goes on in its place among what
    /// waits.
    held: RefCell<Vec<Thread>>,
    /// The address of the one that is about to go on.
    going_on: Cell<usize>,
    waiting: RefCell<VecDeque<Waiting>>,
    /// What came to wait while one of those ran. It goes before the rest of them.
    since: RefCell<VecDeque<Waiting>>,
    /// Set while the next thread the host resumes is to run however little of the turn is
    /// left: the first of a turn, or a slow host would never get on, and the one of
    /// something that was let begin.
    goes: Cell<bool>,
    /// The parallel phases that a resumption point had had when the turn ended in it.
    pub(super) phases: Cell<u32>,
    /// How many modules' ends are being told to their askers, one within another.
    ending: Cell<u32>,
}

/// The most of those, as each takes some of the native stack.
const MOST_ENDING: u32 = 8;

impl Turns {
    /// Whether scripts have to wait for the next turn.
    pub(crate) fn is_behind(&self) -> bool {
        self.behind.get()
    }

    /// Has the turn go on for ever. What may be stopped at the end of one still may be.
    pub(super) fn never_ends(&self) {
        self.until.set(Some(f64::INFINITY));
    }

    /// Whether a thread was stopped at the end of the turn, or is held until that one is
    /// done.
    pub(super) fn has_stopped(&self, thread: &Thread) -> bool {
        let stopped = self.stopped.borrow();
        stopped
            .as_ref()
            .is_some_and(|(stopped, _)| stopped == thread)
            || self.held.borrow().contains(thread)
    }

    /// Whether a thread that is about to run was stopped so before, and goes on.
    pub(super) fn goes_on_with(&self, thread: &Thread) -> bool {
        self.going_on.take() == thread.to_pointer() as usize
    }

    /// Has something wait for the next turn.
    pub(crate) fn put_off(&self, what: impl FnOnce(&Rc<Shared>, &Lua) + 'static) {
        self.behind.set(true);
        self.goes.set(false);
        self.since.borrow_mut().push_back(Box::new(what));
    }

    /// Takes note of a thread that was stopped at the end of the turn after so many seconds.
    pub(super) fn stop(&self, thread: &Thread, ran: f64) {
        pace::go_on();
        let thread = thread.clone();
        if !self.is_behind() {
            self.behind.set(true);
            self.goes.set(false);
            self.stopped.replace(Some((thread, ran)));
            return;
        }
        // The one that was stopped, or that waits for it, is one that this one spawned.
        self.held.borrow_mut().push(thread.clone());
        self.put_off(move |shared, _| {
            shared
                .turns
                .held
                .borrow_mut()
                .retain(|held| *held != thread);
            shared.go_on_with(&thread, ran);
        });
    }
}

impl Shared {
    /// Whether the turn is over, for something the host is about to run of its own accord.
    /// If it is not, the next thread that is resumed is a part of that and is let run.
    pub(crate) fn turn_is_over(&self) -> bool {
        if self.is_inside() || self.turns.goes.get() {
            return false;
        }
        let over = self.turns.is_behind() || self.time_is_up();
        self.turns.goes.set(!over);
        over
    }

    /// Whether what runs is part of something that is in the middle of a call.
    pub(super) fn is_inside(&self) -> bool {
        self.native_depth.get() > 0 || self.parallel.is_now()
    }

    /// Does something now, or once the turns before have been done if this one is over.
    pub(crate) fn in_turn(
        self: &Rc<Self>,
        lua: &Lua,
        what: impl FnOnce(&Rc<Shared>, &Lua) + 'static,
    ) {
        if self.turn_is_over() {
            self.turns.put_off(what);
        } else {
            what(self, lua);
        }
    }

    /// A thread is about to run.
    pub(super) fn begins(&self) {
        self.turns.goes.set(false);
    }

    /// Does work of the engine's own, whose time is not taken from the scripts' turn.
    pub(super) fn beside_the_turn(&self, work: impl FnOnce()) {
        let began = self.turns.until.get().and_then(|_| self.watchdog.now());
        work();
        if let (Some(until), Some(began), Some(now)) =
            (self.turns.until.get(), began, self.watchdog.now())
        {
            self.turns.until.set(Some(until + (now - began).max(0.0)));
        }
    }

    /// Has the turn, if the host gives any, last for at least so many seconds from now.
    pub(super) fn lengthen_turn(&self, seconds: f64) {
        if let (Some(until), Some(now)) = (self.turns.until.get(), self.watchdog.now()) {
            self.turns.until.set(Some(until.max(now + seconds)));
        }
    }

    pub(super) fn time_is_up(&self) -> bool {
        let until = self.turns.until.get();
        until.is_some_and(|until| self.watchdog.now().is_some_and(|now| now >= until))
    }

    /// When a thread that is about to be resumed is to be stopped, if it may be.
    pub(super) fn stops_at(&self, lua: &Lua, by: By) -> Option<f64> {
        let may = match by {
            By::Host => !self.is_inside(),
            // Its askers can wait for it if none of them has anybody waiting in turn.
            By::Asker => pace::may_stop(lua),
            By::Spawner => pace::may_hold(lua),
            By::Caller => false,
        };
        self.turns.until.get().filter(|_| may)
    }

    /// Resumes a thread that was stopped after so many seconds.
    fn go_on_with(&self, thread: &Thread, ran: f64) {
        self.turns.going_on.set(thread.to_pointer() as usize);
        self.watchdog.carry(ran);
        self.resume(thread, Vec::new());
        self.watchdog.carry(0.0);
    }

    /// Has the end of a thread told to those that wait for its module. If the host resumed it,
    /// nobody is in the middle of a call for it any more, so they go on as if the host had
    /// resumed them too.
    pub(super) fn ending(&self, nested: Nested<'_>, tell: impl FnOnce()) {
        let ending = self.turns.ending.get();
        let has_turns = self.turns.until.get().is_some();
        if !has_turns || self.native_depth.get() > 1 {
            tell();
            return;
        }
        drop(nested);
        if ending >= MOST_ENDING {
            // They are resumed in the next turn.
            self.turns.behind.set(true);
        }
        self.turns.ending.set(ending + 1);
        tell();
        self.turns.ending.set(ending);
    }
}

impl Runtime {
    /// Gives scripts so many seconds from now, by the clock the host [has
    /// given](Self::set_clock), and does what the turns before have left. Returns whether
    /// that is all done: if not the host does no more in this frame, and begins another turn
    /// in the next. A host that never calls this never has a script stopped.
    ///
    /// The end is looked at now and then, so a turn may be some tenths of a millisecond
    /// longer, and longer by all that a script does in one call of a host function.
    pub fn begin_turn(&self, seconds: f64) -> bool {
        let shared = &self.shared;
        let turns = &shared.turns;
        turns
            .until
            .set(shared.watchdog.now().map(|now| now + seconds));
        if !turns.behind.replace(false) {
            return true;
        }
        turns.goes.set(true);
        turns.waiting.borrow_mut().append(&mut turns.since.take());
        let stopped = turns.stopped.take();
        if let Some((thread, ran)) = stopped {
            shared.go_on_with(&thread, ran);
        }
        loop {
            // What it left behind comes before what waited behind it.
            let mut since = turns.since.take();
            let mut waiting = turns.waiting.borrow_mut();
            since.append(&mut waiting);
            *waiting = since;
            if turns.is_behind() {
                return false;
            }
            let Some(next) = waiting.pop_front() else {
                break;
            };
            drop(waiting);
            shared.in_turn(&self.lua, next);
        }
        turns.goes.set(false);
        // The events that were queued meanwhile.
        self.resumption_point();
        !turns.is_behind()
    }

    /// Whether the last turn left something undone, so that the tree may be as no script
    /// means it to be seen.
    pub fn is_behind(&self) -> bool {
        self.shared.turns.is_behind()
    }
}
