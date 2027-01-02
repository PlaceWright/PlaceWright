//! The videos of the game's pack that something shows, read once for all that show them.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use placewright_core::video::{sound_of, Facts};
use placewright_pack::Loader;
use placewright_sound::Clip;
use placewright_video::{Film, Soundtrack};

/// Work a host may do away from the frames.
pub type Job = Box<dyn FnOnce() + Send>;

/// Has a job done somewhere else.
pub type Runner = Box<dyn Fn(Job)>;

type Read = Result<(Arc<Film>, Option<Arc<Clip>>), String>;

/// The content id of one that was read, and what came of it.
type Done = (String, Read);

enum State {
    /// It has not come, or is being read elsewhere.
    Coming,
    Reading(Arc<Film>, Box<Soundtrack>),
    Here(Arc<Film>, bool),
    /// It cannot be had.
    Failed,
}

/// Reads a whole video at once.
fn read(bytes: Vec<u8>) -> Read {
    let film = Arc::new(Film::open(bytes)?);
    let mut sound = film.soundtrack()?;
    let mut clip = None;
    while let (Some(sound), None) = (&mut sound, &clip) {
        clip = sound.step()?.map(Arc::new);
    }
    Ok((film, clip))
}

pub(super) struct Films {
    loader: Loader,
    states: HashMap<Rc<str>, State>,
    /// How what is read elsewhere is handed back.
    back: (Sender<Done>, Receiver<Done>),
}

impl Films {
    pub(super) fn new(loader: Loader) -> Films {
        Films {
            loader,
            states: HashMap::new(),
            back: channel(),
        }
    }

    /// The film, and whether it has sound, once both are read. It is asked for when it is
    /// first wanted.
    pub(super) fn get(&mut self, content: &Rc<str>) -> Option<(Arc<Film>, bool)> {
        match self.states.get(content) {
            Some(State::Here(film, sounds)) => Some((Arc::clone(film), *sounds)),
            Some(_) => None,
            None => {
                self.loader.request(content);
                self.states.insert(Rc::clone(content), State::Coming);
                None
            }
        }
    }

    /// What there is to know of a video, as [`get`](Self::get) gives it, or that it cannot
    /// be had.
    pub(super) fn known(&mut self, content: &str) -> Option<Result<Facts, ()>> {
        if let Some(State::Failed) = self.states.get(content) {
            return Some(Err(()));
        }
        let (film, sounds) = self.get(&content.into())?;
        Some(Ok(Facts {
            seconds: film.length(),
            size: film.size(),
            sounds,
        }))
    }

    /// Lets go of what nothing shows any more. One that could not be had is remembered,
    /// so that it is told of once.
    pub(super) fn keep(&mut self, shown: &HashSet<Rc<str>>) {
        self.states
            .retain(|content, state| matches!(state, State::Failed) || shown.contains(content));
    }

    /// Takes what has come and reads on. Gives each sound that is whole now, and a
    /// warning for each video that cannot be had.
    pub(super) fn turn(
        &mut self,
        now: f64,
        runner: Option<&Runner>,
    ) -> (Vec<(String, Arc<Clip>)>, Vec<String>) {
        let (mut sounds, mut warnings) = (Vec::new(), Vec::new());
        for loaded in self.loader.poll(now) {
            let bytes = loaded.result.map(|bytes| bytes.to_vec());
            let bytes = bytes.map_err(|error| error.to_string());
            let content = loaded.id;
            match (bytes, runner) {
                (Ok(bytes), Some(run)) => {
                    let back = self.back.0.clone();
                    run(Box::new(move || {
                        // The client may be gone by now.
                        let _ = back.send((content, read(bytes)));
                    }));
                }
                (Ok(bytes), None) => {
                    let film = Film::open(bytes).map(Arc::new);
                    let begun = film.and_then(|film| Ok((film.soundtrack()?, film)));
                    match begun {
                        Ok((Some(sound), film)) => {
                            self.set(&content, State::Reading(film, Box::new(sound)))
                        }
                        Ok((None, film)) => self.set(&content, State::Here(film, false)),
                        Err(why) => self.fail(&content, &why, &mut warnings),
                    }
                }
                (Err(why), _) => self.fail(&content, &why, &mut warnings),
            }
        }
        while let Ok((content, read)) = self.back.1.try_recv() {
            match read {
                Ok((film, clip)) => {
                    self.set(&content, State::Here(film, clip.is_some()));
                    sounds.extend(clip.map(|clip| (sound_of(&content), clip)));
                }
                Err(why) => self.fail(&content, &why, &mut warnings),
            }
        }
        let mut failed = Vec::new();
        for (content, state) in &mut self.states {
            let State::Reading(film, sound) = state else {
                continue;
            };
            match sound.step() {
                Ok(None) => {}
                Ok(Some(clip)) => {
                    sounds.push((sound_of(content), Arc::new(clip)));
                    *state = State::Here(Arc::clone(film), true);
                }
                Err(why) => failed.push((content.to_string(), why)),
            }
        }
        for (content, why) in failed {
            self.fail(&content, &why, &mut warnings);
        }
        (sounds, warnings)
    }

    /// One that nothing wants any more is let go of as it comes.
    fn set(&mut self, content: &str, state: State) {
        if let Some(was) = self.states.get_mut(content) {
            *was = state;
        }
    }

    fn fail(&mut self, content: &str, why: &str, warnings: &mut Vec<String>) {
        if self.states.contains_key(content) {
            warnings.push(format!("cannot load the video `{content}`: {why}"));
        }
        self.set(content, State::Failed);
    }

    /// How many videos are not ready yet.
    pub(super) fn pending(&self) -> usize {
        let states = self.states.values();
        states
            .filter(|state| matches!(state, State::Coming | State::Reading(..)))
            .count()
    }
}
