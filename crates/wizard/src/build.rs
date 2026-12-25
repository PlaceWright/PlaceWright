//! The build, off the window's thread: the same three calls `placewright-cli build`
//! makes (check the runtimes, bake the packs, write the outputs), each step said as
//! a line of the log, and the packager's report at the end.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::thread::JoinHandle;

use placewright_pack::image::Effort;
use placewright_packager::outputs::{self, Runtimes};
use placewright_packager::Project;

/// The build id the runtimes and the packs must be: this program's, as it is the
/// command's.
pub use placewright_roles::BUILD_ID;

/// What a build that finished made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// Where the outputs are.
    pub out: PathBuf,
    /// The game's build id, which every pack of this build carries.
    pub build: String,
    /// The packager's report: a line for each reference nothing stands for, each
    /// output made and each skipped, as the command prints them.
    pub lines: Vec<String>,
    /// How many files and folders were made: none when every output was skipped.
    pub made: usize,
    /// How many outputs, or parts of them, were skipped.
    pub skipped: usize,
}

/// Builds a project's outputs into `out` from the runtimes, saying each step to
/// `say`, its packs compressed with the given effort. The whole build, on whatever
/// thread calls it.
pub fn run(
    project: &Project,
    runtimes: &Runtimes,
    out: &Path,
    effort: Effort,
    say: &mut dyn FnMut(String),
) -> Result<Report, String> {
    runtimes.check(BUILD_ID)?;
    let built = placewright_packager::build_with(project, BUILD_ID, effort, &mut |progress| {
        say(progress.to_string());
    })?;
    say(format!("writing the outputs to {}", out.display()));
    let written = outputs::write(project, &built, runtimes, out)?;
    Ok(Report {
        out: out.to_owned(),
        build: built.game.index.build.clone(),
        lines: outputs::report(&built, &written),
        made: written.made.len(),
        skipped: written.skipped.len(),
    })
}

/// What the build thread sends.
enum Message {
    Line(String),
    Done(Box<Result<Report, String>>),
}

/// A build running on a thread of its own.
pub struct Running {
    messages: Receiver<Message>,
    thread: Option<JoinHandle<()>>,
}

impl Running {
    /// Starts building `project` on a new thread.
    pub fn start(project: Project, runtimes: PathBuf, out: PathBuf, effort: Effort) -> Running {
        let (send, messages) = channel();
        let thread = std::thread::Builder::new()
            .name("build".to_owned())
            .spawn(move || {
                let lines = send.clone();
                let result = run(
                    &project,
                    &Runtimes { folder: runtimes },
                    &out,
                    effort,
                    &mut |line| {
                        let _ = lines.send(Message::Line(line));
                    },
                );
                let _ = send.send(Message::Done(Box::new(result)));
            })
            .expect("a thread can be started");
        Running {
            messages,
            thread: Some(thread),
        }
    }

    /// The lines said since the last call, and the result if the build is over.
    pub fn poll(&mut self) -> (Vec<String>, Option<Result<Report, String>>) {
        let mut lines = Vec::new();
        loop {
            match self.messages.try_recv() {
                Ok(Message::Line(line)) => lines.push(line),
                Ok(Message::Done(result)) => {
                    self.join();
                    return (lines, Some(*result));
                }
                Err(TryRecvError::Empty) => return (lines, None),
                Err(TryRecvError::Disconnected) => {
                    // The thread ended with no result: it panicked.
                    self.join();
                    return (
                        lines,
                        Some(Err("the build stopped with no result".to_owned())),
                    );
                }
            }
        }
    }

    fn join(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
