//! Something slow to make, such as a pipeline whose shader the driver compiles, made
//! away from the frames that need it when the host can run work elsewhere.
//!
//! The renderer starts no thread: a host that can run work elsewhere hands it a
//! [`Runner`], natively a thread of the host's, and each piece of work is given to it.
//! With none, the work is done where it is first needed. A browser has no other thread
//! to give; its block pipelines are compiled away from the page another way
//! ([`crate::warm`]).

use std::sync::{Arc, Condvar, Mutex};

/// Work a renderer hands its host to run away from its frames.
#[cfg(not(target_arch = "wasm32"))]
pub type Job = Box<dyn FnOnce() + Send>;
/// Work a renderer hands its host to run away from its frames.
#[cfg(target_arch = "wasm32")]
pub type Job = Box<dyn FnOnce()>;

/// What a host runs a renderer's [`Job`]s with.
pub type Runner = Box<dyn Fn(Job)>;

/// The work that makes a `T`.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type Work<T> = Box<dyn FnOnce() -> T + Send>;
#[cfg(target_arch = "wasm32")]
pub(crate) type Work<T> = Box<dyn FnOnce() -> T>;

/// What the work leaves, and what tells a waiter it has.
struct Slot<T> {
    made: Mutex<Option<T>>,
    done: Condvar,
}

enum State<T> {
    /// Not started.
    Waiting(Work<T>),
    /// Given to the runner.
    Coming(Arc<Slot<T>>),
    Ready(T),
}

/// A `T` made by work that may run elsewhere.
pub(crate) struct Later<T> {
    state: State<T>,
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

    /// Whether it is not yet ready to use.
    pub fn waits(&self) -> bool {
        !matches!(self.state, State::Ready(_))
    }

    /// Whether its work has not been started.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn idle(&self) -> bool {
        matches!(self.state, State::Waiting(_))
    }

    /// Takes in what the runner made, if it is done. Says whether it is ready.
    pub fn poll(&mut self) -> bool {
        if let State::Coming(slot) = &self.state {
            let made = slot.made.lock().ok().and_then(|mut made| made.take());
            if let Some(made) = made {
                self.state = State::Ready(made);
            }
        }
        !self.waits()
    }

    /// Makes it here and now, or waits for the runner to finish it.
    pub fn now(&mut self) -> &T {
        let state = std::mem::replace(&mut self.state, State::Coming(Arc::new(empty())));
        self.state = match state {
            State::Waiting(work) => State::Ready(work()),
            State::Coming(slot) => {
                let mut made = slot.made.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if let Some(made) = made.take() {
                        break State::Ready(made);
                    }
                    made = slot.done.wait(made).unwrap_or_else(|e| e.into_inner());
                }
            }
            ready => ready,
        };
        match &self.state {
            State::Ready(made) => made,
            _ => unreachable!("the state was just made ready"),
        }
    }
}

fn empty<T>() -> Slot<T> {
    Slot {
        made: Mutex::new(None),
        done: Condvar::new(),
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl<T: Send + 'static> Later<T> {
    /// Gives the work to `run`, if it has not started.
    pub fn start(&mut self, run: &Runner) {
        if !self.idle() {
            return;
        }
        let slot = Arc::new(empty());
        let State::Waiting(work) =
            std::mem::replace(&mut self.state, State::Coming(Arc::clone(&slot)))
        else {
            return;
        };
        run(Box::new(move || {
            let made = work();
            if let Ok(mut held) = slot.made.lock() {
                *held = Some(made);
            }
            slot.done.notify_all();
        }));
    }
}

#[cfg(target_arch = "wasm32")]
impl<T: 'static> Later<T> {
    /// In a browser there is nowhere else to run it: it is made when first needed.
    pub fn start(&mut self, run: &Runner) {
        let _ = run;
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
        assert_eq!(*later.now(), 7);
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
}
