//! What plays sounds: the commands a runtime gives, and the output that a host hands
//! the clips they name to.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use crate::Clip;

/// Names one playing of a sound, from when it starts until it stops. A sound that is
/// played again gets a new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VoiceId(pub u64);

/// How a sound plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// How loud: 1 plays the clip as it is, 0 is silent.
    pub volume: f32,
    /// How fast, and so how high: 1 is as recorded.
    pub speed: f32,
    /// Whether it starts again at its end.
    pub looped: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            volume: 1.0,
            speed: 1.0,
            looped: false,
        }
    }
}

/// What a runtime asks of whatever plays its sounds.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Fetch the sound now, so that it is ready when it is played.
    Load { content: String },
    /// Start playing the sound `content` names, `from` seconds into it.
    Play {
        voice: VoiceId,
        content: String,
        settings: Settings,
        from: f64,
    },
    /// Play on with new settings.
    Set { voice: VoiceId, settings: Settings },
    /// Stop playing.
    Stop { voice: VoiceId },
}

/// Where sounds are heard: a device, the page's audio, or a recording for tests. It
/// is handed clips that have already loaded.
pub trait Output {
    /// Starts playing `clip`, which `content` names, `from` seconds into it. A voice
    /// that is not looped stops by itself at the clip's end.
    fn play(
        &mut self,
        voice: VoiceId,
        content: &str,
        clip: Arc<Clip>,
        settings: Settings,
        from: f64,
    );
    /// Changes how a voice plays. A voice that has stopped is left alone.
    fn set(&mut self, voice: VoiceId, settings: Settings);
    /// Stops a voice. A voice that has stopped is left alone.
    fn stop(&mut self, voice: VoiceId);
}

/// An output that plays nothing: for a host with no audio device, or one told to
/// stay hidden.
#[derive(Clone, Copy, Debug, Default)]
pub struct Silent;

impl Output for Silent {
    fn play(&mut self, _: VoiceId, _: &str, _: Arc<Clip>, _: Settings, _: f64) {}
    fn set(&mut self, _: VoiceId, _: Settings) {}
    fn stop(&mut self, _: VoiceId) {}
}

/// One thing an output was told, as a [`Recording`] keeps it.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    Play {
        voice: VoiceId,
        content: String,
        /// How long the clip is, in seconds.
        seconds: f64,
        settings: Settings,
        from: f64,
    },
    Set {
        voice: VoiceId,
        settings: Settings,
    },
    Stop {
        voice: VoiceId,
    },
}

/// An output that keeps what it is told, for tests. Its clones share one list.
#[derive(Clone, Debug, Default)]
pub struct Recording(Rc<RefCell<Vec<Heard>>>);

impl Recording {
    pub fn new() -> Recording {
        Recording::default()
    }

    /// Everything it was told, in order.
    pub fn heard(&self) -> Vec<Heard> {
        self.0.borrow().clone()
    }

    /// The content of each sound it was told to play, in order.
    pub fn played(&self) -> Vec<String> {
        let heard = self.0.borrow();
        let plays = heard.iter().filter_map(|heard| match heard {
            Heard::Play { content, .. } => Some(content.clone()),
            _ => None,
        });
        plays.collect()
    }
}

impl Output for Recording {
    fn play(
        &mut self,
        voice: VoiceId,
        content: &str,
        clip: Arc<Clip>,
        settings: Settings,
        from: f64,
    ) {
        self.0.borrow_mut().push(Heard::Play {
            voice,
            content: content.to_owned(),
            seconds: clip.seconds(),
            settings,
            from,
        });
    }

    fn set(&mut self, voice: VoiceId, settings: Settings) {
        self.0.borrow_mut().push(Heard::Set { voice, settings });
    }

    fn stop(&mut self, voice: VoiceId) {
        self.0.borrow_mut().push(Heard::Stop { voice });
    }
}
