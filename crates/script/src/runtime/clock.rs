//! What time it is. This crate reads no clock: the host gives one, and without one time
//! is the scheduler's, from zero, so a run is the same each time.

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{Function, Table};

use crate::runtime::Shared;

type Read = Rc<dyn Fn() -> f64>;
type Offset = Rc<dyn Fn(f64) -> f64>;

/// The host's clock and time zone.
#[derive(Default)]
pub(crate) struct Clock {
    now: RefCell<Option<Read>>,
    offset: RefCell<Option<Offset>>,
}

impl Clock {
    pub(crate) fn set(&self, now: Read) {
        *self.now.borrow_mut() = Some(now);
    }

    pub(crate) fn set_offset(&self, offset: Offset) {
        *self.offset.borrow_mut() = Some(offset);
    }

    /// Whether the host gave a clock.
    pub(crate) fn is_real(&self) -> bool {
        self.now.borrow().is_some()
    }

    /// Seconds local time is ahead of UTC at a moment, in seconds since 1970. None if
    /// the host named no time zone.
    pub(crate) fn local_offset(&self, moment: f64) -> f64 {
        let offset = self.offset.borrow().clone();
        offset.map_or(0.0, |offset| offset(moment))
    }
}

impl Shared {
    /// Seconds since the start of 1970, UTC, as the host's clock tells them; without one
    /// the simulated seconds since the runtime was made.
    pub(crate) fn unix_time(&self) -> f64 {
        let now = self.clock.now.borrow().clone();
        match now {
            Some(now) => now(),
            None => self.scheduler.borrow().time(),
        }
    }

    /// Seconds from any fixed moment, as fine as the host's clock is.
    pub(crate) fn precise_time(&self) -> f64 {
        let precise = self.clock.is_real().then(|| self.watchdog.now()).flatten();
        precise.unwrap_or_else(|| self.scheduler.borrow().time())
    }
}

/// The time zone of the machine, asked of Luau's own `os` library: the difference
/// between the local date of a moment, read as if it were UTC, and the moment.
pub(crate) fn machine_offset(os: &Table) -> mlua::Result<Offset> {
    let (date, time): (Function, Function) = (os.raw_get("date")?, os.raw_get("time")?);
    Ok(Rc::new(move |moment| {
        let moment = moment.floor();
        let shown = date
            .call::<Table>(("*t", moment))
            .and_then(|local| time.call::<f64>(local));
        shown.map_or(0.0, |shown| shown - moment)
    }))
}
