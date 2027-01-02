//! Reading places, off the window's thread: a large place takes seconds to read,
//! most of them in its scripts, and the window goes on drawing and says how far it is.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::thread::JoinHandle;

use placewright_packager::assets::Seen;
use placewright_packager::report::{inspect_with, Stage};
use placewright_packager::{PlaceReport, Project};

/// What reading one place came to: its report, or why it cannot be read.
pub type Read = Result<PlaceReport, String>;

/// What the thread sends.
enum Message {
    /// The file now being read, by its place in the list, and the stage it is at.
    At(usize, Stage),
    Done(Vec<Read>),
}

/// How far the reading is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    /// The name of the file being read.
    pub file: String,
    /// What is being done to it.
    pub stage: Stage,
    /// The steps done and all there are: a step is one stage of one file.
    pub steps: (usize, usize),
    /// Which file it is, counted from one, and how many there are.
    pub files: (usize, usize),
}

/// What a place is shown as: its file's name, or for a project folder, whose files are all
/// called alike, what the place is called.
pub fn title_of(place: &Path) -> String {
    if placewright_project::is_project(place) {
        return placewright_project::name_of(place);
    }
    let name = place.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// A place to read.
#[derive(Clone, Debug)]
pub struct ToRead {
    /// The place file, or the project of a place that is a folder.
    pub file: PathBuf,
    /// The place file that the project is laid over.
    pub world: Option<PathBuf>,
}

impl ToRead {
    /// Every place of a game, in order.
    pub fn of(project: &Project) -> Vec<ToRead> {
        let places = project.places.iter();
        places
            .map(|place| ToRead {
                file: project.place_path(place),
                world: project.world_path(place),
            })
            .collect()
    }
}

/// Places being read on a thread of their own.
pub struct Scanning {
    files: Vec<ToRead>,
    at: (usize, Stage),
    messages: Receiver<Message>,
    thread: Option<JoinHandle<()>>,
}

impl Scanning {
    /// Starts reading the places, in order, on a new thread.
    pub fn start(files: Vec<ToRead>) -> Scanning {
        let (send, messages) = channel();
        let paths = files.clone();
        let thread = std::thread::Builder::new()
            .name("places".to_owned())
            .spawn(move || {
                let mut reads = Vec::new();
                for (n, place) in paths.iter().enumerate() {
                    let read = inspect_with(&place.file, place.world.as_deref(), &mut |stage| {
                        let _ = send.send(Message::At(n, stage));
                    });
                    // The tree is not kept: only the report leaves the thread.
                    reads.push(read.map(|(_, report)| report));
                }
                let _ = send.send(Message::Done(reads));
            })
            .expect("a thread can be started");
        Scanning {
            files,
            at: (0, Stage::File),
            messages,
            thread: Some(thread),
        }
    }

    pub fn progress(&self) -> Progress {
        let (n, stage) = self.at;
        let stages = Stage::ALL.len();
        let done = Stage::ALL.iter().position(|&s| s == stage).unwrap_or(0);
        let name = self.files.get(n).map(|place| title_of(&place.file));
        Progress {
            file: name.unwrap_or_default(),
            stage,
            steps: (n * stages + done, self.files.len() * stages),
            files: (n + 1, self.files.len()),
        }
    }

    /// Takes what the thread has said. What each file came to, in order, once all are
    /// read.
    pub fn poll(&mut self) -> Option<Vec<Read>> {
        loop {
            match self.messages.try_recv() {
                Ok(Message::At(n, stage)) => self.at = (n, stage),
                Ok(Message::Done(reads)) => {
                    self.join();
                    return Some(reads);
                }
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    // The thread ended with no result: it panicked.
                    self.join();
                    let stopped = |_: &ToRead| Err("reading the place stopped".to_owned());
                    return Some(self.files.iter().map(stopped).collect());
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

/// The files of an assets folder being read on a thread of their own: a folder of
/// thousands takes seconds the first time it is looked at.
pub struct Looking {
    /// How many files are read, and how many there are.
    at: (usize, usize),
    messages: Receiver<Result<(usize, usize), Box<Seen>>>,
    thread: Option<JoinHandle<()>>,
}

impl Looking {
    /// Starts reading the folder's files on a new thread.
    pub fn start(folder: PathBuf) -> Looking {
        let (send, messages) = channel();
        let thread = std::thread::Builder::new()
            .name("assets".to_owned())
            .spawn(move || {
                let seen = Seen::of_folder(&folder, &mut |done, of| {
                    let _ = send.send(Ok((done, of)));
                });
                let _ = send.send(Err(Box::new(seen)));
            })
            .expect("a thread can be started");
        Looking {
            at: (0, 0),
            messages,
            thread: Some(thread),
        }
    }

    /// How many files are read, and how many there are.
    pub fn progress(&self) -> (usize, usize) {
        self.at
    }

    /// Takes what the thread has said. What it read, once it has read it all; nothing
    /// read if it stopped with no result.
    pub fn poll(&mut self) -> Option<Seen> {
        loop {
            let seen = match self.messages.try_recv() {
                Ok(Ok(at)) => {
                    self.at = at;
                    continue;
                }
                Ok(Err(seen)) => *seen,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => Seen::default(),
            };
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
            return Some(seen);
        }
    }
}
