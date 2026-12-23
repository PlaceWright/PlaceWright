//! Something slow to make, such as a pipeline whose shader the driver compiles, made
//! away from the frames that need it when the host can run work elsewhere.
//!
//! The renderer starts no thread: a host that can run work elsewhere hands it a
//! [`Runner`], natively a thread of the host's, and each piece of work is given to it.
//! With none, the work is done where it is first needed. A browser has no other thread
//! to give, but compiles pipelines on its own if asked to ([`crate::device::warm`]), so
//! there each piece of work is given to the device.

#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, Condvar, Mutex};

#[cfg(target_arch = "wasm32")]
use crate::device::warm::{self, Warming};

/// Work a renderer hands its host to run away from its frames.
#[cfg(not(target_arch = "wasm32"))]
pub type Job = Box<dyn FnOnce() + Send>;
/// Work a renderer hands its host to run away from its frames.
#[cfg(target_arch = "wasm32")]
pub type Job = Box<dyn FnOnce()>;

/// What a host runs a renderer's [`Job`]s with.
pub type Runner = Box<dyn Fn(Job)>;

/// Where work is done away from the frames: the host's runner, or in a browser the
/// device, which compiles the pipelines the work makes with it.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type Away = Runner;
#[cfg(target_arch = "wasm32")]
pub(crate) type Away = wgpu::Device;

/// The work that makes a `T`. A browser does it twice ([`crate::device::warm`]).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type Work<T> = Box<dyn Fn() -> T + Send>;
#[cfg(target_arch = "wasm32")]
pub(crate) type Work<T> = Box<dyn Fn() -> T>;

/// Work that is being done elsewhere.
#[cfg(not(target_arch = "wasm32"))]
struct Coming<T>(Arc<Slot<T>>);
#[cfg(target_arch = "wasm32")]
struct Coming<T> {
    work: Work<T>,
    warming: Warming,
}

/// What the work leaves, and what tells a waiter it has.
#[cfg(not(target_arch = "wasm32"))]
struct Slot<T> {
    made: Mutex<Option<Result<T, String>>>,
    done: Condvar,
}

enum State<T> {
    /// Not started.
    Waiting(Work<T>),
    /// Being done elsewhere.
    Coming(Coming<T>),
    Ready(T),
    /// The work panicked, for the reason given.
    Failed(String),
}

/// A `T` made by work that may run elsewhere.
pub(crate) struct Later<T> {
    state: State<T>,
}

/// Does `work`, giving why it panicked if it did, so a failure is told rather than
/// waited on.
fn done<T>(work: &Work<T>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).map_err(|panic| {
        panic
            .downcast_ref::<&str>()
            .map(|why| (*why).to_owned())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "it stopped".to_owned())
    })
}

impl<T: 'static> Later<T> {
    pub fn new(work: Work<T>) -> Self {
        Later {
            state: State::Waiting(work),
        }
    }

    /// The thing, if it has been made and taken in.
    pub fn get(&self) -> Option<&T> {
        match &self.state {
            State::Ready(made) => Some(made),
            _ => None,
        }
    }

    /// Why the work failed, if it did.
    pub fn failed(&self) -> Option<&str> {
        match &self.state {
            State::Failed(why) => Some(why),
            _ => None,
        }
    }

    /// Whether it is neither made nor failed.
    pub fn waits(&self) -> bool {
        matches!(self.state, State::Waiting(_) | State::Coming(_))
    }

    /// Whether its work has not been started.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn idle(&self) -> bool {
        matches!(self.state, State::Waiting(_))
    }

    /// Takes in what was made elsewhere, if it is done. Says whether it is ready.
    pub fn poll(&mut self) -> bool {
        if let State::Coming(coming) = &self.state {
            match coming.take() {
                Some(Ok(made)) => self.state = State::Ready(made),
                Some(Err(why)) => self.state = State::Failed(why),
                None => {}
            }
        }
        self.get().is_some()
    }

    /// Makes it here and now, or waits for the runner to finish it, which a browser
    /// cannot: there it is made here all the same. `None` if the work failed.
    pub fn now(&mut self) -> Option<&T> {
        let state = std::mem::replace(&mut self.state, State::Failed(String::new()));
        let made = match state {
            State::Waiting(work) => done(&work),
            State::Coming(coming) => coming.wait(),
            State::Ready(made) => Ok(made),
            State::Failed(why) => Err(why),
        };
        self.state = match made {
            Ok(made) => State::Ready(made),
            Err(why) => State::Failed(why),
        };
        self.get()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn empty<T>() -> Slot<T> {
    Slot {
        made: Mutex::new(None),
        done: Condvar::new(),
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl<T: Send + 'static> Later<T> {
    /// Gives the work to `away`, if it has not started.
    pub fn start(&mut self, away: &Away) {
        if !self.idle() {
            return;
        }
        let slot = Arc::new(empty());
        let coming = Coming(Arc::clone(&slot));
        let State::Waiting(work) = std::mem::replace(&mut self.state, State::Coming(coming)) else {
            return;
        };
        away(Box::new(move || {
            // Whatever becomes of the work, the slot is filled, so nothing waits on
            // it for ever.
            let made = done(&work);
            if let Ok(mut held) = slot.made.lock() {
                *held = Some(made);
            }
            slot.done.notify_all();
        }));
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl<T> Coming<T> {
    /// What came of the work, once it is done.
    fn take(&self) -> Option<Result<T, String>> {
        self.0.made.lock().ok()?.take()
    }

    fn wait(self) -> Result<T, String> {
        let mut made = self.0.made.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(made) = made.take() {
                return made;
            }
            made = self.0.done.wait(made).unwrap_or_else(|e| e.into_inner());
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl<T: 'static> Later<T> {
    /// Has the browser compile what the work makes, if it has not started.
    pub fn start(&mut self, away: &Away) {
        let state = std::mem::replace(&mut self.state, State::Failed(String::new()));
        self.state = match state {
            State::Waiting(work) => match warm::start(away, &work) {
                Some(warming) => State::Coming(Coming { work, warming }),
                None => State::Waiting(work),
            },
            other => other,
        };
    }
}

#[cfg(target_arch = "wasm32")]
impl<T> Coming<T> {
    fn take(&self) -> Option<Result<T, String>> {
        self.warming.take(&self.work)
    }

    fn wait(self) -> Result<T, String> {
        self.take().unwrap_or_else(|| done(&self.work))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn work_with_no_runner_is_done_where_it_is_first_needed() {
        let mut later = Later::new(Box::new(|| 7));
        assert!(later.waits() && later.idle());
        assert!(!later.poll());
        assert_eq!(later.now(), Some(&7));
        assert_eq!(later.get(), Some(&7));
    }

    #[test]
    fn work_given_to_a_runner_is_taken_in_once_done() {
        // A runner that keeps the work to run when the test says.
        let kept: Rc<RefCell<Vec<Job>>> = Rc::default();
        let runner: Runner = {
            let kept = Rc::clone(&kept);
            Box::new(move |job| kept.borrow_mut().push(job))
        };
        let mut later = Later::new(Box::new(|| "made"));
        later.start(&runner);
        assert!(!later.idle());
        assert!(!later.poll(), "not run yet");
        for job in kept.borrow_mut().drain(..) {
            job();
        }
        assert!(later.poll());
        assert_eq!(later.get(), Some(&"made"));
        // Started once only.
        later.start(&runner);
        assert!(kept.borrow().is_empty());
    }

    #[test]
    fn work_that_panics_is_a_failure_not_a_wait() {
        let kept: Rc<RefCell<Vec<Job>>> = Rc::default();
        let runner: Runner = {
            let kept = Rc::clone(&kept);
            Box::new(move |job| kept.borrow_mut().push(job))
        };
        let mut later: Later<u8> = Later::new(Box::new(|| panic!("the shader is wrong")));
        later.start(&runner);
        for job in kept.borrow_mut().drain(..) {
            job();
        }
        assert!(!later.poll() && !later.waits());
        assert_eq!(later.failed(), Some("the shader is wrong"));
        // Made where it is needed, the same.
        let mut here: Later<u8> = Later::new(Box::new(|| panic!("no")));
        assert!(here.now().is_none());
        assert_eq!(here.failed(), Some("no"));
    }
}
