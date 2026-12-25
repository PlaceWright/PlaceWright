//! Threads that carry out requests, each waiting on one at a time.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};

use placewright_roles::RequestId;

/// The most requests under way at once; the rest wait their turn.
const MOST_THREADS: usize = 32;

type Work<Q, A> = Arc<dyn Fn(Q) -> A + Send + Sync>;

/// Carries out requests on threads it starts as they are needed. Dropping it waits for
/// none: what is under way is finished and heard by nobody.
pub(crate) struct Pool<Q, A> {
    work: Work<Q, A>,
    hand: Sender<(RequestId, Q)>,
    to_do: Arc<Mutex<Receiver<(RequestId, Q)>>>,
    answer: Sender<(RequestId, A)>,
    answers: Receiver<(RequestId, A)>,
    /// How many requests are under way or wait.
    busy: Arc<AtomicUsize>,
    threads: usize,
    last: u64,
}

impl<Q: Send + 'static, A: Send + 'static> Pool<Q, A> {
    pub(crate) fn new(work: impl Fn(Q) -> A + Send + Sync + 'static) -> Pool<Q, A> {
        let (hand, to_do) = mpsc::channel();
        let (answer, answers) = mpsc::channel();
        Pool {
            work: Arc::new(work),
            hand,
            to_do: Arc::new(Mutex::new(to_do)),
            answer,
            answers,
            busy: Arc::default(),
            threads: 0,
            last: 0,
        }
    }

    pub(crate) fn request(&mut self, request: Q) -> RequestId {
        self.last += 1;
        let id = RequestId(self.last);
        let busy = self.busy.fetch_add(1, Ordering::Relaxed) + 1;
        if busy > self.threads && self.threads < MOST_THREADS {
            self.start_thread();
        }
        // The other end is in `self`.
        let _ = self.hand.send((id, request));
        id
    }

    fn start_thread(&mut self) {
        let (work, to_do) = (Arc::clone(&self.work), Arc::clone(&self.to_do));
        let (answer, busy) = (self.answer.clone(), Arc::clone(&self.busy));
        let started = std::thread::Builder::new()
            .name("placewright-web".to_owned())
            .spawn(move || loop {
                // One idle thread waits for the next request, the others for the lock.
                let next = to_do.lock().unwrap_or_else(PoisonError::into_inner).recv();
                let Ok((id, request)) = next else { return };
                let answered = work(request);
                busy.fetch_sub(1, Ordering::Relaxed);
                if answer.send((id, answered)).is_err() {
                    return;
                }
            });
        // With no thread more, those there are take it in turn; with none at all the
        // next request tries again.
        self.threads += usize::from(started.is_ok());
    }

    pub(crate) fn poll(&mut self) -> Vec<(RequestId, A)> {
        self.answers.try_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_request_that_waits_holds_up_no_other() {
        let (open, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let mut pool = Pool::new(move |waits: bool| {
            if waits {
                let _ = gate.lock().unwrap().recv();
            }
            waits
        });
        let slow = pool.request(true);
        let quick = pool.request(false);
        let answers = |pool: &mut Pool<bool, bool>| loop {
            let answers = pool.poll();
            if !answers.is_empty() {
                return answers;
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(answers(&mut pool), [(quick, false)]);
        open.send(()).unwrap();
        assert_eq!(answers(&mut pool), [(slow, true)]);
        assert_eq!(pool.threads, 2);
    }

    #[test]
    fn there_are_no_more_threads_than_the_most() {
        let mut pool = Pool::new(|n: usize| n);
        for n in 0..200 {
            pool.request(n);
        }
        assert!(pool.threads <= MOST_THREADS);
        let mut answered = 0;
        while answered < 200 {
            answered += pool.poll().len();
            std::thread::yield_now();
        }
    }
}
