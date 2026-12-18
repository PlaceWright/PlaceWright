//! The thread an endpoint's `tokio` runtime runs on.

use std::future::Future;
use std::sync::{Mutex, MutexGuard};
use std::thread::JoinHandle;

use tokio::sync::oneshot;

/// Locks a mutex, ignoring poisoning: each critical section is a single push, pop or
/// assignment, so the data stays consistent after any panic.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// One thread, `placewright-quic`, running a current-thread runtime until its work is
/// done. Dropping the driver tells the work to stop and waits for the thread to end.
///
/// The runtime's own tasks never hold a driver, so the last one is always dropped
/// outside the thread it would wait for.
pub(crate) struct Driver {
    /// Dropped to say the driver is gone.
    shutdown: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Driver {
    /// Starts the thread and runs `main` on it. `main` is given a receiver that
    /// completes when the driver is dropped. If the thread or the runtime cannot be
    /// made, `fail` is called with why, and `main` never runs.
    pub fn start<M, F>(main: M, fail: impl FnOnce(String) + Send + 'static) -> Driver
    where
        M: FnOnce(oneshot::Receiver<()>) -> F + Send + 'static,
        F: Future<Output = ()>,
    {
        let (shutdown, gone) = oneshot::channel();
        // `fail` is needed on this side if the thread cannot start, and on the other
        // if the runtime cannot be built; the slot hands it to whichever comes first.
        let fail = std::sync::Arc::new(Mutex::new(Some(fail)));
        let thread_fail = fail.clone();
        let thread = std::thread::Builder::new()
            .name("placewright-quic".to_owned())
            .spawn(move || {
                match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime.block_on(main(gone)),
                    Err(error) => {
                        if let Some(fail) = lock(&thread_fail).take() {
                            fail(format!("cannot start the network runtime: {error}"));
                        }
                    }
                }
            });
        let thread = match thread {
            Ok(thread) => Some(thread),
            Err(error) => {
                if let Some(fail) = lock(&fail).take() {
                    fail(format!("cannot start the network thread: {error}"));
                }
                None
            }
        };
        Driver {
            shutdown: Some(shutdown),
            thread,
        }
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        self.shutdown = None;
        if let Some(thread) = self.thread.take() {
            if thread.thread().id() != std::thread::current().id() {
                let _ = thread.join();
            }
        }
    }
}
