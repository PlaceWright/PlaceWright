//! A thread that does what waits, such as a database's queries, for a caller that must
//! not: work crosses to it on a channel and what comes of it crosses back.
//!
//! - [`Worker`] is the thread and the way to it.
//! - [`RequestWorker`] is the caller's side of a role that is asked and then polled:
//!   a [`DataStore`](placewright_roles::DataStore), a [`MemoryStore`](placewright_roles::MemoryStore) or
//!   [`Messaging`](placewright_roles::Messaging). [`StoreWorker`] is the first two's.
//! - [`UserWorker`] is the caller's side of [`UserRecords`], whose calls wait.
//!
//! What a thread runs on, such as a `tokio` runtime, is its own business: nothing here
//! knows of one, so the caller's side works inside a runtime as well as outside.

use std::collections::VecDeque;
use std::io;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::JoinHandle;

use placewright_roles::{
    Credential, DataError, DataResult, MemoryError, MessagingError, MessagingEvent, RequestId,
    UserRecord, UserRecords,
};

/// How a worker's thread says whether it could open what it works on.
pub struct Opened(Sender<Result<(), String>>);

impl Opened {
    /// Says it once: whoever opens the worker waits for it.
    pub fn tell(&self, result: Result<(), String>) {
        let _ = self.0.send(result);
    }
}

/// Why a worker did not open.
#[derive(Debug)]
pub enum OpenError {
    /// Its thread could not be started.
    Thread(io::Error),
    /// The thread could not open what it works on, for the reason it gave.
    Failed(String),
    /// The thread ended without a word.
    Stopped,
}

/// A thread that carries out jobs in the order they are handed to it. It is `Send`.
/// Dropping it has the jobs already handed over carried out, then waits for the thread
/// to end.
pub struct Worker<J> {
    /// The way to the thread; `None` only while the worker is dropped.
    hand: Option<Box<dyn Fn(J) + Send + Sync>>,
    thread: Option<JoinHandle<()>>,
}

impl<J: Send + 'static> Worker<J> {
    /// Starts a thread named `name` that runs `run`, and waits for it to say on
    /// [`Opened`] that it is ready. `run` takes jobs until the channel closes.
    pub fn open(
        name: &str,
        run: impl FnOnce(&Opened, Receiver<J>) + Send + 'static,
    ) -> Result<Self, OpenError> {
        let (jobs, to_do) = mpsc::channel();
        let hand = move |job| {
            let _ = jobs.send(job);
        };
        Worker::open_with(name, hand, move |opened| run(opened, to_do))
    }

    /// As [`open`](Worker::open), for a thread that takes its jobs in a way of its own:
    /// `hand` puts a job on its channel, which must close when `hand` is dropped.
    pub fn open_with(
        name: &str,
        hand: impl Fn(J) + Send + Sync + 'static,
        run: impl FnOnce(&Opened) + Send + 'static,
    ) -> Result<Self, OpenError> {
        let (opened, was_opened) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || run(&Opened(opened)))
            .map_err(OpenError::Thread)?;
        match was_opened.recv() {
            Ok(Ok(())) => Ok(Worker {
                hand: Some(Box::new(hand)),
                thread: Some(thread),
            }),
            Ok(Err(why)) => Err(OpenError::Failed(why)),
            Err(_) => Err(OpenError::Stopped),
        }
    }
}

impl<J> Worker<J> {
    /// Hands a job over and returns at once. If the thread is gone the job is dropped.
    pub fn hand(&self, job: J) {
        if let Some(hand) = &self.hand {
            hand(job);
        }
    }
}

impl<J> Drop for Worker<J> {
    fn drop(&mut self) {
        // With the way in gone the thread carries out what is queued, then ends.
        self.hand = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What a [`RequestWorker`]'s poll hands out.
pub trait Answer {
    /// The request this is the one answer to, if it is one.
    fn answers(&self) -> Option<RequestId>;

    /// The answer to a request that will not be carried out.
    fn failed(id: RequestId, why: String) -> Self;
}

/// An error a store that is gone fails its requests with.
pub trait Failure {
    fn failed(why: String) -> Self;
}

impl Failure for DataError {
    fn failed(why: String) -> Self {
        DataError::Failed(why)
    }
}

impl Failure for MemoryError {
    fn failed(why: String) -> Self {
        MemoryError::Failed(why)
    }
}

impl<T, E: Failure> Answer for (RequestId, Result<T, E>) {
    fn answers(&self) -> Option<RequestId> {
        Some(self.0)
    }

    fn failed(id: RequestId, why: String) -> Self {
        (id, Err(E::failed(why)))
    }
}

impl Answer for MessagingEvent {
    fn answers(&self) -> Option<RequestId> {
        match self {
            MessagingEvent::Done(id, _) => Some(*id),
            MessagingEvent::Message(_) => None,
        }
    }

    fn failed(id: RequestId, why: String) -> Self {
        MessagingEvent::Done(id, Err(MessagingError::Failed(why)))
    }
}

/// The caller's side of a role that is asked and then polled, with its thread. Every
/// request gets one answer, even when the thread is gone. Dropping it carries out the
/// requests already made.
pub struct RequestWorker<Q, A> {
    /// Dropped first, while the thread can still answer.
    worker: Worker<(RequestId, Q)>,
    answers: Receiver<A>,
    /// The requests not answered yet, oldest first.
    waiting: VecDeque<RequestId>,
    /// The last request id given out.
    last_request: u64,
    stopped: &'static str,
}

/// The caller's side of a data store or a memory store.
pub type StoreWorker<Q, R = DataResult> = RequestWorker<Q, (RequestId, R)>;

/// The thread's side of a [`StoreWorker`]: the requests made and where replies go.
pub struct StoreRequests<Q, R = DataResult> {
    requests: Receiver<(RequestId, Q)>,
    replies: Sender<(RequestId, R)>,
}

impl<Q, R> StoreRequests<Q, R> {
    /// Carries out each request in turn until the store is dropped.
    pub fn answer_each(self, mut carry_out: impl FnMut(Q) -> R) {
        while let Ok((id, request)) = self.requests.recv() {
            // Nobody hears the reply while the store is dropped; the work is still done.
            let _ = self.replies.send((id, carry_out(request)));
        }
    }
}

impl<Q, R> StoreWorker<Q, R>
where
    Q: Send + 'static,
    R: Send + 'static,
    (RequestId, R): Answer,
{
    /// Starts the thread, as [`Worker::open`] does. `stopped` is why a request fails
    /// once the thread is gone.
    pub fn open(
        name: &str,
        stopped: &'static str,
        run: impl FnOnce(&Opened, StoreRequests<Q, R>) + Send + 'static,
    ) -> Result<Self, OpenError> {
        let (jobs, requests) = mpsc::channel();
        let hand = move |job| {
            let _ = jobs.send(job);
        };
        RequestWorker::open_with(name, stopped, hand, move |opened, replies| {
            run(opened, StoreRequests { requests, replies });
        })
    }
}

impl<Q: Send + 'static, A: Answer + Send + 'static> RequestWorker<Q, A> {
    /// Starts the thread, as [`Worker::open_with`] does. `stopped` is why a request
    /// fails once the thread is gone.
    pub fn open_with(
        name: &str,
        stopped: &'static str,
        hand: impl Fn((RequestId, Q)) + Send + Sync + 'static,
        run: impl FnOnce(&Opened, Sender<A>) + Send + 'static,
    ) -> Result<Self, OpenError> {
        let (from_thread, answers) = mpsc::channel();
        let worker = Worker::open_with(name, hand, move |opened| run(opened, from_thread))?;
        Ok(RequestWorker {
            worker,
            answers,
            waiting: VecDeque::new(),
            last_request: 0,
            stopped,
        })
    }

    /// Hands a request over and returns its id at once.
    pub fn request(&mut self, request: Q) -> RequestId {
        self.last_request += 1;
        let id = RequestId(self.last_request);
        self.waiting.push_back(id);
        // If the thread is gone the next poll finds that out and answers.
        self.worker.hand((id, request));
        id
    }

    /// What has arrived since the last call, oldest first. Returns at once.
    pub fn poll(&mut self) -> Vec<A> {
        let mut arrived = Vec::new();
        loop {
            match self.answers.try_recv() {
                Ok(answer) => {
                    if let Some(id) = answer.answers() {
                        self.waiting.retain(|waiting| *waiting != id);
                    }
                    arrived.push(answer);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    // The thread is gone: nothing still waited for will be done.
                    let stopped = self.stopped;
                    let unanswered = self.waiting.drain(..);
                    arrived.extend(unanswered.map(|id| A::failed(id, stopped.to_owned())));
                    break;
                }
            }
        }
        arrived
    }
}

type UserJob = (Credential, Sender<Result<UserRecord, String>>);

/// The caller's side of user records kept by a thread. A call waits for its answer.
pub struct UserWorker(Worker<UserJob>);

/// The thread's side of a [`UserWorker`]: the credentials asked about.
pub struct UserRequests(Receiver<UserJob>);

impl UserRequests {
    /// Answers each call in turn until the records are dropped.
    pub fn answer_each(self, mut user_for: impl FnMut(&Credential) -> Result<UserRecord, String>) {
        while let Ok((credential, reply)) = self.0.recv() {
            let _ = reply.send(user_for(&credential));
        }
    }
}

impl UserWorker {
    /// Starts the thread, as [`Worker::open`] does.
    pub fn open(
        name: &str,
        run: impl FnOnce(&Opened, UserRequests) + Send + 'static,
    ) -> Result<Self, OpenError> {
        Worker::open(name, move |opened, jobs| run(opened, UserRequests(jobs))).map(UserWorker)
    }
}

impl UserRecords for UserWorker {
    fn user_for(&mut self, credential: &Credential) -> Result<UserRecord, String> {
        let (reply, answer) = mpsc::channel();
        // A job the thread will not do is dropped with its reply, which ends the wait.
        self.0.hand((credential.clone(), reply));
        answer
            .recv()
            .map_err(|_| "the user records' thread stopped".to_owned())?
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use placewright_roles::{DataReply, GuestPublicKey, Info, Version};

    fn stored(n: u64) -> DataResult {
        Ok(DataReply::Stored(Version(n), Info::default()))
    }

    /// Polls until `count` answers have come.
    fn wait(store: &mut StoreWorker<u64>, count: usize) -> Vec<(RequestId, DataResult)> {
        let mut arrived = Vec::new();
        while arrived.len() < count {
            arrived.extend(store.poll());
            std::thread::yield_now();
        }
        arrived
    }

    #[test]
    fn requests_are_answered_in_order_and_those_queued_are_done_before_the_drop_ends() {
        let done = Arc::new(Mutex::new(Vec::new()));
        let seen = done.clone();
        let mut store = StoreWorker::open("test", "stopped", move |opened, requests| {
            opened.tell(Ok(()));
            requests.answer_each(|n: u64| {
                seen.lock().unwrap().push(n);
                stored(n)
            });
        })
        .unwrap();
        let ids = [store.request(7), store.request(8)];
        assert_eq!(
            wait(&mut store, 2),
            [(ids[0], stored(7)), (ids[1], stored(8))]
        );
        for n in 0..100 {
            store.request(n);
        }
        drop(store);
        assert_eq!(done.lock().unwrap().len(), 102);
    }

    #[test]
    fn a_thread_that_is_gone_answers_every_request_with_why() {
        let mut store = StoreWorker::open("test", "it stopped", |opened, requests| {
            opened.tell(Ok(()));
            // Answers one request and ends.
            let (id, n) = requests.requests.recv().unwrap();
            requests.replies.send((id, stored(n))).unwrap();
        })
        .unwrap();
        let ids = [store.request(1), store.request(2)];
        let failed = |id| (id, Err(DataError::Failed("it stopped".to_owned())));
        assert_eq!(wait(&mut store, 2), [(ids[0], stored(1)), failed(ids[1])]);
        let late = store.request(3);
        assert_eq!(store.poll(), [failed(late)]);
        assert_eq!(store.poll(), []);
    }

    #[test]
    fn a_worker_that_does_not_open_says_why() {
        let failed = Worker::<()>::open("test", |opened, _| opened.tell(Err("no".to_owned())));
        assert!(matches!(failed, Err(OpenError::Failed(why)) if why == "no"));
        let silent = Worker::<()>::open("test", |_, _| {});
        assert!(matches!(silent, Err(OpenError::Stopped)));
    }

    #[test]
    fn user_records_whose_thread_is_gone_are_an_error_and_not_a_wait() {
        let mut users = UserWorker::open("test", |opened, _| opened.tell(Ok(()))).unwrap();
        let credential = Credential::GuestKey(GuestPublicKey([1; 32]));
        assert_eq!(
            users.user_for(&credential),
            Err("the user records' thread stopped".to_owned())
        );
    }
}
