//! What the client's sounds are heard through: the clips its runtime names, fetched
//! from the game's pack as they are first named, and the host's output they and the mix
//! are handed to.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use placewright_pack::Loader;
use placewright_sound::mix::{Kind, Link, Mix, Node, NodeId};
use placewright_sound::{Clip, Command, Output, Reader, Reading};

use crate::video::Heard;

/// A waveform asked for before its clip had come.
struct Asked {
    ticket: u64,
    content: String,
    from: f64,
    to: f64,
    samples: usize,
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
    waveforms: Vec<Asked>,
    /// The mix the runtime last gave, and what is heard of videos beside it.
    mix: Mix,
    videos: Vec<Heard>,
}

/// The number of the device in a mix that has none of the runtime's.
const DEVICE: NodeId = NodeId(u64::MAX);

/// A mix with the voices of videos in it. They go straight to the device.
fn with_videos(mix: &Mix, videos: &[Heard]) -> Mix {
    let mut mix = mix.clone();
    if videos.is_empty() {
        return mix;
    }
    let device = mix.nodes.iter().find(|node| node.kind == Kind::Output);
    let device = match device {
        Some(node) => node.id,
        None => {
            mix.nodes.push(Node {
                id: DEVICE,
                kind: Kind::Output,
            });
            DEVICE
        }
    };
    for heard in videos {
        mix.nodes.push(Node {
            id: heard.node,
            kind: Kind::Voice(heard.voice.clone()),
        });
        mix.links.push(Link {
            place: heard.place,
            ..Link::plain(heard.node, device)
        });
    }
    mix
}

/// What came of one turn of [`Sounds::run`].
#[derive(Debug, Default)]
pub struct Turn {
    /// Each clip that came, and how long it is in seconds.
    pub loaded: Vec<(String, f64)>,
    /// A warning for each clip that cannot be had.
    pub warnings: Vec<String>,
    /// The answer to each waveform asked for, by its ticket.
    pub waveforms: Vec<(u64, Vec<f32>)>,
    /// What the output measures of what it plays; none from one that plays nothing.
    pub reading: Option<Reading>,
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
            waveforms: Vec::new(),
            mix: Mix::default(),
            videos: Vec::new(),
        }
    }

    /// Hands the output the sounds of the videos that have come, and has it play what is
    /// heard of videos now.
    pub(crate) fn hear_videos(&mut self, clips: Vec<(String, Arc<Clip>)>, heard: Vec<Heard>) {
        for (name, clip) in clips {
            self.output.clip(&name, clip);
        }
        if self.videos != heard {
            self.videos = heard;
            self.output.mix(&with_videos(&self.mix, &self.videos));
        }
    }

    fn ask(&mut self, content: &str) {
        if self.asked.insert(content.to_owned()) {
            self.loader.request(content);
        }
    }

    /// Carries out `commands` in order, then hands the output the clips that have come.
    /// `now` is the host's clock in seconds.
    pub fn run(&mut self, commands: Vec<Command>, now: f64) -> Turn {
        for command in commands {
            match command {
                Command::Load { content } => self.ask(&content),
                Command::Mix(mix) => {
                    self.output.mix(&with_videos(&mix, &self.videos));
                    self.mix = mix;
                }
                Command::Waveform {
                    ticket,
                    content,
                    from,
                    to,
                    samples,
                } => {
                    self.ask(&content);
                    self.waveforms.push(Asked {
                        ticket,
                        content,
                        from,
                        to,
                        samples,
                    });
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
                    self.output.clip(&content, Arc::clone(&clip));
                    self.clips.insert(content, clip);
                }
                Err(error) => {
                    turn.warnings
                        .push(format!("cannot load the sound `{content}`: {error}"));
                    self.failed.insert(content);
                }
            }
        }
        let Sounds {
            waveforms,
            clips,
            failed,
            ..
        } = self;
        waveforms.retain(|asked| {
            let samples = match clips.get(&asked.content) {
                Some(clip) => clip.waveform(asked.from, asked.to, asked.samples),
                None if failed.contains(&asked.content) => Vec::new(),
                None => return true,
            };
            turn.waveforms.push((asked.ticket, samples));
            false
        });
        turn.reading = self.output.reading();
        turn
    }

    /// How many clips are asked for and are not yet ready.
    pub fn pending(&self) -> usize {
        self.loader.pending() + self.reading.len()
    }
}
