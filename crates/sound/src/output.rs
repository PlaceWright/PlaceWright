//! What plays sounds: the commands a runtime gives, and the output that a host hands
//! the clips and the mix to.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use crate::engine::Reading;
use crate::mix::{Mix, NodeId, Voice};
use crate::Clip;

/// What a runtime asks of whatever plays its sounds.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Fetch the sound now, so that it is ready when it is played.
    Load { content: String },
    /// Play this from now on, in place of the last.
    Mix(Mix),
    /// Say what a stretch of a clip looks like, as [`Clip::waveform`] has it. `ticket`
    /// names the answer.
    Waveform {
        ticket: u64,
        content: String,
        from: f64,
        to: f64,
        samples: usize,
    },
}

/// Where sounds are heard: a device, the page's audio, or a recording for tests.
pub trait Output {
    /// Hands it the clip `content` names, once it has loaded.
    fn clip(&mut self, content: &str, clip: Arc<Clip>);
    /// Plays `mix` from now on. A voice whose clip has not come waits for it.
    fn mix(&mut self, mix: &Mix);
    /// What it measures of what it plays, or None for one that plays nothing.
    fn reading(&mut self) -> Option<Reading>;
}

/// An output that plays nothing: for a host with no audio device, or one told to
/// stay hidden.
#[derive(Clone, Copy, Debug, Default)]
pub struct Silent;

impl Output for Silent {
    fn clip(&mut self, _: &str, _: Arc<Clip>) {}
    fn mix(&mut self, _: &Mix) {}
    fn reading(&mut self) -> Option<Reading> {
        None
    }
}

/// How a voice plays, as a [`Recording`] keeps it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub volume: f32,
    pub speed: f64,
    pub looped: bool,
}

impl Settings {
    fn of(voice: &Voice) -> Settings {
        Settings {
            volume: voice.volume,
            speed: voice.speed,
            looped: voice.looped,
        }
    }
}

/// One thing that became of a voice, as a [`Recording`] keeps it.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// It started, or went on from another place.
    Play {
        voice: NodeId,
        content: String,
        /// How long the clip is, in seconds.
        seconds: f64,
        settings: Settings,
        from: f64,
    },
    Set {
        voice: NodeId,
        settings: Settings,
    },
    Stop {
        voice: NodeId,
    },
}

#[derive(Debug, Default)]
struct Kept {
    heard: Vec<Heard>,
    lengths: HashMap<String, f64>,
    mix: Mix,
    /// The voices that have started, and how each last was.
    voices: Vec<(NodeId, Voice)>,
}

/// An output that keeps what becomes of each voice, for tests. Its clones share one list.
#[derive(Clone, Debug, Default)]
pub struct Recording(Rc<RefCell<Kept>>);

impl Recording {
    pub fn new() -> Recording {
        Recording::default()
    }

    /// Everything that became of its voices, in order.
    pub fn heard(&self) -> Vec<Heard> {
        self.0.borrow().heard.clone()
    }

    /// The content of each sound that started, in order.
    pub fn played(&self) -> Vec<String> {
        let kept = self.0.borrow();
        let plays = kept.heard.iter().filter_map(|heard| match heard {
            Heard::Play { content, .. } => Some(content.clone()),
            _ => None,
        });
        plays.collect()
    }

    /// The mix it plays now.
    pub fn playing(&self) -> Mix {
        self.0.borrow().mix.clone()
    }
}

impl Kept {
    /// Finds what became of each voice since the last look.
    fn look(&mut self) {
        let Kept {
            heard,
            lengths,
            mix,
            voices,
        } = self;
        voices.retain(|(id, _)| {
            let stays = mix.voices().any(|(other, _)| other == *id);
            if !stays {
                heard.push(Heard::Stop { voice: *id });
            }
            stays
        });
        for (id, voice) in mix.voices() {
            // A voice starts only once its clip has come.
            let Some(&seconds) = lengths.get(&voice.content) else {
                continue;
            };
            let settings = Settings::of(voice);
            let was = voices.iter_mut().find(|(other, _)| *other == id);
            if let Some((_, was)) = was {
                let same = was.cue == voice.cue && was.content == voice.content;
                let before = Settings::of(was);
                *was = voice.clone();
                if same {
                    if before != settings {
                        heard.push(Heard::Set {
                            voice: id,
                            settings,
                        });
                    }
                    continue;
                }
            } else {
                voices.push((id, voice.clone()));
            }
            heard.push(Heard::Play {
                voice: id,
                content: voice.content.clone(),
                seconds,
                settings,
                from: voice.from,
            });
        }
    }
}

impl Output for Recording {
    fn clip(&mut self, content: &str, clip: Arc<Clip>) {
        let mut kept = self.0.borrow_mut();
        kept.lengths.insert(content.to_owned(), clip.seconds());
        kept.look();
    }

    fn mix(&mut self, mix: &Mix) {
        let mut kept = self.0.borrow_mut();
        kept.mix = mix.clone();
        kept.look();
    }

    fn reading(&mut self) -> Option<Reading> {
        None
    }
}

/// Where each voice of a mix has got to, for an output that starts after the runtime
/// did: a page may play nothing until its player has pressed something.
#[derive(Clone, Debug, Default)]
pub struct Late(HashMap<NodeId, (u64, f64)>);

impl Late {
    /// Notes the voices of a mix that is not heard yet. `now` is any clock in seconds.
    pub fn note(&mut self, mix: &Mix, now: f64) {
        let was = std::mem::take(&mut self.0);
        for (id, voice) in mix.voices() {
            let since = match was.get(&id) {
                Some((cue, since)) if *cue == voice.cue => *since,
                _ => now,
            };
            self.0.insert(id, (voice.cue, since));
        }
    }

    /// The mix, with each voice it noted going on from where it would be by now.
    pub fn catch_up(&self, mix: &Mix, now: f64) -> Mix {
        let mut mix = mix.clone();
        for node in &mut mix.nodes {
            let crate::mix::Kind::Voice(voice) = &mut node.kind else {
                continue;
            };
            if let Some((cue, since)) = self.0.get(&node.id) {
                if *cue == voice.cue {
                    voice.from += (now - since).max(0.0) * voice.speed;
                    let [low, high] = voice.round;
                    if voice.looped && voice.from >= high && high > low {
                        voice.from = low + (voice.from - high) % (high - low);
                    }
                }
            }
        }
        mix
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mix::{Kind, Node};

    fn mix(voices: &[(u64, Voice)]) -> Mix {
        let nodes = voices.iter().map(|(id, voice)| Node {
            id: NodeId(*id),
            kind: Kind::Voice(voice.clone()),
        });
        Mix {
            nodes: nodes.collect(),
            links: Vec::new(),
        }
    }

    #[test]
    fn a_recording_keeps_what_becomes_of_each_voice() {
        let recording = Recording::new();
        let mut output = recording.clone();
        let voice = Voice::of("a");
        output.mix(&mix(&[(1, voice.clone())]));
        assert!(recording.heard().is_empty(), "its clip has not come");
        output.clip("a", Arc::new(Clip::mono(10, vec![0.0; 20])));
        assert_eq!(recording.played(), ["a"]);
        let louder = Voice {
            volume: 2.0,
            ..voice.clone()
        };
        output.mix(&mix(&[(1, louder.clone())]));
        let again = Voice {
            cue: 2,
            from: 0.5,
            ..louder
        };
        output.mix(&mix(&[(1, again)]));
        output.mix(&Mix::default());
        let heard = recording.heard();
        assert!(matches!(&heard[1], Heard::Set { settings, .. } if settings.volume == 2.0));
        assert!(
            matches!(&heard[2], Heard::Play { from, seconds, .. } if (*from, *seconds) == (0.5, 2.0))
        );
        assert_eq!(heard[3], Heard::Stop { voice: NodeId(1) });
        assert_eq!(heard.len(), 4);
    }

    #[test]
    fn a_late_output_catches_up() {
        let mut late = Late::default();
        let voice = Voice {
            speed: 2.0,
            from: 1.0,
            ..Voice::of("a")
        };
        let first = mix(&[(1, voice.clone())]);
        late.note(&first, 10.0);
        let both = mix(&[(1, voice.clone()), (2, voice)]);
        late.note(&both, 12.0);
        let caught = late.catch_up(&both, 13.0);
        let from: Vec<f64> = caught.voices().map(|(_, voice)| voice.from).collect();
        assert_eq!(from, [7.0, 3.0]);
    }
}
