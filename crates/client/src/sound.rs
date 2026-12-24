//! What the client's sounds are heard through: the clips its runtime names, fetched
//! from the game's pack as they are first named, and the host's output they are
//! handed to once they have come.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use placewright_pack::Loader;
use placewright_sound::{Clip, Command, Output, Reader, Settings, VoiceId};

/// A voice asked to play before its clip had come.
struct Waiting {
    voice: VoiceId,
    content: String,
    settings: Settings,
    from: f64,
}

/// Turns a runtime's sound commands into what an output plays.
pub struct Sounds {
    loader: Loader,
    output: Box<dyn Output>,
    clips: HashMap<String, Arc<Clip>>,
    /// The clips that cannot be had, each warned of once.
    failed: HashSet<String>,
    asked: HashSet<String>,
    /// The clips that have come and are being read, a stretch of each to a turn.
    reading: Vec<(String, Reader)>,
    waiting: Vec<Waiting>,
}

/// What came of one turn of [`Sounds::run`].
#[derive(Debug, Default)]
pub struct Turn {
    /// Each clip that came, and how long it is in seconds.
    pub loaded: Vec<(String, f64)>,
    /// A warning for each clip that cannot be had.
    pub warnings: Vec<String>,
}

impl Sounds {
    /// Fetches clips through a loader over the game's pack and plays them on `output`.
    pub fn new(loader: Loader, output: Box<dyn Output>) -> Sounds {
        Sounds {
            loader,
            output,
            clips: HashMap::new(),
            failed: HashSet::new(),
            asked: HashSet::new(),
            reading: Vec::new(),
            waiting: Vec::new(),
        }
    }

    fn ask(&mut self, content: &str) {
        if self.asked.insert(content.to_owned()) {
            self.loader.request(content);
        }
    }

    /// Carries out `commands` in order, then takes the clips that have come: each
    /// starts the voices that waited for it. `now` is the host's clock in seconds.
    pub fn run(&mut self, commands: Vec<Command>, now: f64) -> Turn {
        for command in commands {
            match command {
                Command::Load { content } => self.ask(&content),
                Command::Play {
                    voice,
                    content,
                    settings,
                    from,
                } => match self.clips.get(&content) {
                    Some(clip) => {
                        let clip = Arc::clone(clip);
                        self.output.play(voice, &content, clip, settings, from);
                    }
                    None if self.failed.contains(&content) => {}
                    None => {
                        self.ask(&content);
                        self.waiting.push(Waiting {
                            voice,
                            content,
                            settings,
                            from,
                        });
                    }
                },
                Command::Set { voice, settings } => {
                    match self.waiting.iter_mut().find(|w| w.voice == voice) {
                        Some(waiting) => waiting.settings = settings,
                        None => self.output.set(voice, settings),
                    }
                }
                Command::Stop { voice } => {
                    let before = self.waiting.len();
                    self.waiting.retain(|waiting| waiting.voice != voice);
                    if self.waiting.len() == before {
                        self.output.stop(voice);
                    }
                }
            }
        }

        let mut turn = Turn::default();
        let mut read = Vec::new();
        for loaded in self.loader.poll(now) {
            let bytes = loaded.result.map_err(|error| error.to_string());
            match bytes.and_then(|bytes| Reader::open(bytes.to_vec())) {
                Ok(reader) => self.reading.push((loaded.id, reader)),
                Err(why) => read.push((loaded.id, Err(why))),
            }
        }
        self.reading
            .retain_mut(|(content, reader)| match reader.step().transpose() {
                None => true,
                Some(clip) => {
                    read.push((std::mem::take(content), clip));
                    false
                }
            });
        for (content, clip) in read {
            match clip {
                Ok(clip) => {
                    let clip = Arc::new(clip);
                    turn.loaded.push((content.clone(), clip.seconds()));
                    let (start, wait): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waiting)
                        .into_iter()
                        .partition(|waiting| waiting.content == content);
                    self.waiting = wait;
                    for waiting in start {
                        let clip = Arc::clone(&clip);
                        let settings = waiting.settings;
                        self.output
                            .play(waiting.voice, &content, clip, settings, waiting.from);
                    }
                    self.clips.insert(content, clip);
                }
                Err(error) => {
                    turn.warnings
                        .push(format!("cannot load the sound `{content}`: {error}"));
                    self.waiting.retain(|waiting| waiting.content != content);
                    self.failed.insert(content);
                }
            }
        }
        turn
    }

    /// How many clips are asked for and are not yet ready.
    pub fn pending(&self) -> usize {
        self.loader.pending() + self.reading.len()
    }
}
