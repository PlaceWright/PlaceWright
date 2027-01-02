//! The log: what the coordinator, its machines, its game servers and their scripts write,
//! kept in files in the save folder's `log` for the panel to show.
//!
//! Whoever writes never waits. A [`Queue`] takes what there is room for, holds each writer
//! to a share of its own and counts what it leaves out; [`Keeping`] has a thread that puts
//! it in the [`files`]. An agent has a [`Queue`] too, which it empties into its news. A log
//! that cannot be written is said once, and the game runs on.

mod files;
mod line;
mod queue;
mod search;

use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub use line::{clean, Level, Line, Writer};
pub use queue::Queue;

use crate::wall_clock;
use files::Files;
use search::{search, Found};
pub(crate) use search::{Cursor, Search};

/// The folder's name in the save folder.
pub const FOLDER: &str = "log";

/// The most bytes of lines written to the file at once.
const MOST_AT_ONCE: usize = 256 * 1024;
/// How often the thread looks whether lines left out are to be told of.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// How long what is still to be written is waited for when the log ends.
const END_WITHIN: Duration = Duration::from_secs(5);

/// The log, for whoever writes to it and whoever reads it.
#[derive(Clone)]
pub struct Log(Arc<Inner>);

struct Inner {
    folder: PathBuf,
    queue: Queue,
    /// Why it cannot be written, while it cannot.
    fault: Mutex<Option<String>>,
    /// One search reads the files at a time.
    searching: tokio::sync::Semaphore,
}

/// The thread that writes the log's files. All that the log was given is written when this
/// is dropped.
pub struct Keeping {
    log: Log,
    done: mpsc::Receiver<()>,
}

impl Keeping {
    /// Starts the log of a save folder.
    pub fn start(save: &Path) -> Result<Keeping, String> {
        let log = Log(Arc::new(Inner {
            folder: save.join(FOLDER),
            queue: Queue::default(),
            fault: Mutex::default(),
            searching: tokio::sync::Semaphore::new(1),
        }));
        let (finish, done) = mpsc::channel::<()>();
        let writes = log.clone();
        std::thread::Builder::new()
            .name("log".to_owned())
            .spawn(move || {
                writes.write_on();
                drop(finish);
            })
            .map_err(|error| format!("cannot start the log's thread: {error}"))?;
        Ok(Keeping { log, done })
    }

    pub fn log(&self) -> Log {
        self.log.clone()
    }
}

impl Drop for Keeping {
    fn drop(&mut self) {
        self.log.0.queue.close();
        // A disk that does not answer does not keep the game from ending.
        let _ = self.done.recv_timeout(END_WITHIN);
    }
}

impl Log {
    /// Writes a line, as [`Queue::push`] does.
    pub fn push(&self, line: Line) {
        self.0.queue.push(line, Instant::now());
    }

    /// Writes lines that have been through a [`Queue`] elsewhere.
    pub fn pass(&self, lines: Vec<Line>) {
        self.0.queue.pass(lines);
    }

    /// Whoever wrote something since the log was started.
    pub(crate) fn writers(&self) -> Vec<Writer> {
        self.0.queue.writers()
    }

    pub(crate) fn fault(&self) -> Option<String> {
        let fault = self.0.fault.lock();
        fault.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Looks for lines, off the thread that asks, and after any other search.
    pub(crate) async fn search(&self, asked: Search) -> Result<Found, String> {
        let turn = self.0.searching.acquire().await;
        let _turn = turn.map_err(|error| error.to_string())?;
        let folder = self.0.folder.clone();
        let looking = tokio::task::spawn_blocking(move || search(&folder, &asked));
        let found = looking.await.map_err(|error| error.to_string())?;
        found.map_err(|error| format!("the log cannot be read: {error}"))
    }

    fn write_on(&self) {
        let mut files = None;
        let mut has_said = false;
        while let Some(lines) = self.0.queue.wait(MOST_AT_ONCE, LOOK_EVERY) {
            if lines.is_empty() {
                continue;
            }
            let now = wall_clock();
            let text: String = lines.iter().map(Line::encode).collect();
            let wrote = Files::opened(&mut files, &self.0.folder)
                .and_then(|files| files.write(now, text.as_bytes()));
            let fault = wrote.err().map(|error| error.to_string());
            if let Some(why) = fault.as_ref().filter(|_| !has_said) {
                has_said = true;
                let folder = self.0.folder.display();
                eprintln!(
                    "warning: the log cannot be written in `{folder}`, and the game runs on: {why}"
                );
            }
            *self.0.fault.lock().unwrap_or_else(PoisonError::into_inner) = fault;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_that_cannot_be_written_does_not_stop_who_writes() {
        let save = std::env::temp_dir().join(format!("placewright-no-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&save);
        std::fs::create_dir_all(&save).unwrap();
        // A file is where its folder would be.
        std::fs::write(save.join(FOLDER), b"").unwrap();
        let keeping = Keeping::start(&save).unwrap();
        let log = keeping.log();
        let line = |text: &str| Line::new(5, Level::Info, Writer::Coordinator, None, text);
        let began = Instant::now();
        while log.fault().is_none() {
            log.push(line("lost"));
            assert!(began.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        }
        // It goes on by itself once it can.
        std::fs::remove_file(save.join(FOLDER)).unwrap();
        while log.fault().is_some() {
            log.push(line("kept"));
            assert!(began.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        }
        log.push(line("the last"));
        drop(keeping);
        let found = search(&save.join(FOLDER), &Search::default()).unwrap();
        assert_eq!(found.lines[0].1.text, "the last");
        std::fs::remove_dir_all(&save).unwrap();
    }
}
