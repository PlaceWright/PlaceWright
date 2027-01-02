//! What the client's videos show: the videos, fetched from the game's pack as they are
//! first named, and the picture of each `VideoFrame` and `VideoPlayer`. Of a `VideoFrame`
//! also its time and its signals, and what of it is heard; the runtime has those of a
//! player.
//!
//! See `.claude/docs/design/video.md`.

mod films;
mod hearing;

use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use placewright_core::value::CFrame;
use placewright_core::video::{self, sound_of, Facts, Pictures};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_pack::Loader;
use placewright_script::VideoLoaded;
use placewright_sound::mix::{NodeId, Place, Voice};
use placewright_sound::Clip;
use placewright_video::{Film, Picture, Projector};

use films::Films;
pub use films::{Job, Runner};
use hearing::Ear;

/// How many pictures one turn decodes to catch up: where it is done between the frames,
/// and where it is done elsewhere.
const MOST_HERE: usize = 3;
const MOST_THERE: usize = 60;

/// The seconds a video's sound may be from its picture before it is put right. A pitch
/// that the Doppler effect moved moves the sound's own time.
const OUT_OF_STEP: f64 = 0.12;

/// The voice of a video in the client's mix.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Heard {
    pub node: NodeId,
    pub voice: Voice,
    pub place: Option<Place>,
}

/// What came of one turn of [`Videos::run`].
#[derive(Default)]
pub(crate) struct Turn {
    /// The sound of each video that has come.
    pub clips: Vec<(String, Arc<Clip>)>,
    /// All that is heard of videos now.
    pub heard: Vec<Heard>,
    pub warnings: Vec<String>,
}

/// What decodes the pictures of a frame, wherever it is.
enum Decoder {
    Here(Box<Projector>),
    /// It is at work elsewhere.
    Away,
}

/// A video and what decodes its pictures, for one that shows it.
struct Reel {
    film: Option<Arc<Film>>,
    decoder: Option<Decoder>,
    /// Another number for each video it is given: what was decoded of the last is then
    /// thrown away.
    turn: u64,
}

/// One `VideoPlayer` that has a video.
struct Player {
    content: Rc<str>,
    reel: Reel,
}

/// One `VideoFrame` that is in an interface.
struct Showing {
    content: Option<Rc<str>>,
    reel: Reel,
    has_sound: bool,
    playing: bool,
    /// The seconds into the video, as `TimePosition` was last set here.
    time: f64,
    node: NodeId,
    /// How often the sound was put somewhere, where it was then, and where it is.
    cue: u64,
    from: f64,
    sound_at: f64,
    /// Where its part was a frame ago.
    was: Option<[f32; 3]>,
}

type Decoded = (InstanceId, u64, Box<Projector>, Option<Picture>);

/// Plays the `VideoFrame`s of a client's tree, and shows its `VideoPlayer`s.
pub struct Videos {
    films: Films,
    runner: Option<Runner>,
    showing: BTreeMap<InstanceId, Showing>,
    players: BTreeMap<InstanceId, Player>,
    back: (Sender<Decoded>, Receiver<Decoded>),
    /// How many were ever shown, which numbers their voices.
    made: u64,
    ear: Option<[f32; 3]>,
    /// What has come since the last frame.
    came: Turn,
}

/// The interface a frame is in, if it is in one the player may see, and whether nothing
/// it is in is hidden.
fn layer_of(
    model: &DataModel,
    id: InstanceId,
    roots: &[Option<InstanceId>],
) -> Option<(InstanceId, bool)> {
    let is = |id, class| model.is_a(id, class) == Ok(true);
    let mut shows = true;
    let mut layer = None;
    let mut at = id;
    loop {
        if layer.is_none() {
            if is(at, "GuiObject") {
                shows &= model.read(at).flag("Visible", true);
            } else if is(at, "LayerCollector") {
                shows &= model.read(at).flag("Enabled", true);
                layer = Some(at);
            }
        }
        at = model.parent(at).ok()??;
        if roots.contains(&Some(at)) {
            return Some((layer?, shows));
        }
    }
}

impl Reel {
    fn new(turn: u64, film: Option<Arc<Film>>) -> Reel {
        Reel {
            film,
            decoder: None,
            turn,
        }
    }

    /// Takes another film, or none.
    fn change(&mut self, film: Option<Arc<Film>>) {
        *self = Reel::new(self.turn + 1, film);
    }

    /// Has the picture at a time decoded, unless it is shown already.
    fn show(
        &mut self,
        model: &DataModel,
        id: InstanceId,
        time: f64,
        runner: Option<&Runner>,
        back: &Sender<Decoded>,
    ) {
        let Some(film) = &self.film else {
            return;
        };
        let decoder = self
            .decoder
            .get_or_insert_with(|| Decoder::Here(Box::new(Projector::new(Arc::clone(film)))));
        let Decoder::Here(projector) = decoder else {
            return;
        };
        if !projector.is_due(time) {
            return;
        }
        let Some(run) = runner else {
            if let Some(picture) = projector.turn_to(time, MOST_HERE) {
                Pictures::of(model).put(id, picture.size, picture.rgba);
            }
            return;
        };
        let Decoder::Here(mut projector) = std::mem::replace(decoder, Decoder::Away) else {
            return;
        };
        let (back, turn) = (back.clone(), self.turn);
        run(Box::new(move || {
            let picture = projector.turn_to(time, MOST_THERE);
            // The client may be gone by now.
            let _ = back.send((id, turn, projector, picture));
        }));
    }
}

impl Showing {
    /// Puts the sound where the picture is.
    fn cue(&mut self) {
        self.cue += 1;
        self.from = self.time;
        self.sound_at = self.time;
    }

    fn set_time(&mut self, model: &mut DataModel, id: InstanceId, time: f64) {
        self.time = time;
        // As with a sound, no script is told that it goes on.
        let _ = model.set_unchecked_quietly(id, "TimePosition", Value::Number(time));
    }

    /// Takes the video the frame names now, if it is another.
    fn follow_content(&mut self, model: &mut DataModel, id: InstanceId, fresh: bool) {
        let content = video::content(model, id);
        if !fresh && content == self.content {
            return;
        }
        self.content = content;
        self.reel.change(None);
        Pictures::of(model).remove(id);
        tell_of(model, id, None);
        // A place may have it start part way, and so may the script that names another.
        let position = model.read(id).wide_number("TimePosition", 0.0);
        if !fresh && position == self.time {
            self.set_time(model, id, 0.0);
            self.cue();
        }
    }

    /// Goes on by a frame of `passed` seconds, and fires what comes of it.
    fn play(
        &mut self,
        model: &mut DataModel,
        id: InstanceId,
        passed: f64,
    ) -> Result<(), placewright_core::Error> {
        video::tell(model, id)?;
        let read = model.read(id);
        let playing = read.flag("Playing", false);
        let looped = read.flag("Looped", false);
        let position = read.wide_number("TimePosition", 0.0);
        let Some(length) = self.reel.film.as_ref().map(|film| film.length()) else {
            return Ok(());
        };
        let starts = playing && !self.playing;
        self.playing = playing;
        let mut time = self.time;
        let moved = position != time;
        if moved {
            time = position.max(0.0).min(length);
        }
        if starts && time >= length {
            time = 0.0;
        }
        if starts || moved {
            self.time = time;
            self.cue();
        }
        if playing && !starts {
            time += passed;
        }
        if playing && time >= length {
            if looped && length > 0.0 {
                self.time = time % length;
                self.cue();
                time = self.time;
                video::fire(model, id, video::DID_LOOP);
            } else {
                time = length;
                self.playing = false;
                video::end(model, id)?;
            }
        }
        if time != position {
            self.set_time(model, id, time);
        }
        Ok(())
    }

    /// Its voice, if it is heard at all.
    fn hear(
        &mut self,
        model: &DataModel,
        id: InstanceId,
        layer: InstanceId,
        ear: &Ear,
        passed: f64,
    ) -> Option<Heard> {
        let (place, speed) = ear.hears(model, id, layer, &mut self.was);
        let content = sound_of(self.content.as_ref()?);
        if !self.playing || !self.has_sound || self.reel.film.is_none() {
            return None;
        }
        if self.sound_at != self.time {
            self.sound_at += passed * speed;
        }
        if (self.sound_at - self.time).abs() > OUT_OF_STEP {
            self.cue();
        }
        let voice = Voice {
            volume: model.read(id).number("Volume", 1.0).clamp(0.0, 100.0),
            speed,
            cue: self.cue,
            from: self.from,
            ..Voice::of(content)
        };
        Some(Heard {
            node: self.node,
            voice,
            place,
        })
    }
}

/// Sets what a frame says of its video.
fn tell_of(model: &mut DataModel, id: InstanceId, film: Option<&Film>) {
    let [width, height] = film.map_or([0; 2], Film::size);
    for (property, value) in [
        ("IsLoaded", Value::Bool(film.is_some())),
        ("TimeLength", Value::Number(film.map_or(0.0, Film::length))),
        ("Resolution", Value::Vector2([width as f32, height as f32])),
    ] {
        if model.get(id, property).as_ref() != Ok(&value) {
            let _ = model.set_unchecked(id, property, value);
        }
    }
}

impl Videos {
    /// Fetches videos through a loader over the game's pack. Without a
    /// [runner](Self::set_runner) they are decoded between the frames.
    pub fn new(loader: Loader) -> Videos {
        Videos {
            films: Films::new(loader),
            runner: None,
            showing: BTreeMap::new(),
            players: BTreeMap::new(),
            back: channel(),
            made: 0,
            ear: None,
            came: Turn::default(),
        }
    }

    /// Has videos read and decoded by `runner`.
    pub fn set_runner(&mut self, runner: Runner) {
        self.runner = Some(runner);
    }

    /// How many videos are asked for and are not yet ready.
    pub fn pending(&self) -> usize {
        self.films.pending()
    }

    /// Takes the videos that have come. What [`run`](Self::run) gives has them. `now` is
    /// the host's clock.
    pub(crate) fn take(&mut self, now: f64) {
        let (clips, warnings) = self.films.turn(now, self.runner.as_ref());
        self.came.clips.extend(clips);
        self.came.warnings.extend(warnings);
    }

    /// What there is to know of a video, which is asked for when it is first wanted.
    pub(crate) fn known(&mut self, content: &str) -> Option<Result<Facts, ()>> {
        self.films.known(content)
    }

    /// Goes on by a frame. `player` is whose interface shows, `listener` where that player
    /// hears from, `passed` the seconds since the last frame, `loaded` what the players of the
    /// runtime load or have loaded, and `displays` the one each display shows.
    pub(crate) fn run(
        &mut self,
        model: &mut DataModel,
        player: Option<InstanceId>,
        listener: Option<CFrame>,
        passed: f64,
        loaded: Vec<VideoLoaded>,
        displays: BTreeMap<InstanceId, InstanceId>,
    ) -> Turn {
        let mut turn = std::mem::take(&mut self.came);
        while let Ok((id, of, projector, picture)) = self.back.1.try_recv() {
            let frame = self.showing.get_mut(&id).map(|showing| &mut showing.reel);
            let player = self.players.get_mut(&id).map(|player| &mut player.reel);
            let Some(reel) = frame.or(player).filter(|reel| reel.turn == of) else {
                continue;
            };
            reel.decoder = Some(Decoder::Here(projector));
            if let Some(picture) = picture {
                Pictures::of(model).put(id, picture.size, picture.rgba);
            }
        }

        let own = player.and_then(|player| {
            let found = model.find_first_child_of_class(player, "PlayerGui");
            found.ok().flatten()
        });
        let roots = [own, model.service("Workspace"), model.service("CoreGui")];
        let frames: Vec<_> = model
            .instances_of(video::CLASS)
            .filter_map(|id| Some((id, layer_of(model, id, &roots)?)))
            .collect();
        self.showing.retain(|id, _| {
            let stays = frames.iter().any(|(shown, _)| shown == id);
            if !stays {
                Pictures::of(model).remove(*id);
            }
            stays
        });

        let ear = Ear::of(model, listener, &mut self.ear, passed);
        let mut wanted = HashSet::new();
        for (id, (layer, shows)) in frames {
            let fresh = !self.showing.contains_key(&id);
            let made = &mut self.made;
            let showing = self.showing.entry(id).or_insert_with(|| {
                *made += 1;
                Showing {
                    content: None,
                    // Unlike any it had before it was last hidden away.
                    reel: Reel::new(*made << 32, None),
                    has_sound: false,
                    playing: false,
                    time: 0.0,
                    // The runtime numbers its own from the other end.
                    node: NodeId(u64::MAX - *made),
                    cue: 0,
                    from: 0.0,
                    sound_at: 0.0,
                    was: None,
                }
            });
            showing.follow_content(model, id, fresh);
            if let Some(content) = &showing.content {
                wanted.insert(Rc::clone(content));
                if showing.reel.film.is_none() {
                    if let Some((film, has_sound)) = self.films.get(content) {
                        tell_of(model, id, Some(&film));
                        showing.reel.film = Some(film);
                        showing.has_sound = has_sound;
                        video::fire(model, id, video::LOADED);
                    }
                }
            }
            // It fails for an instance that is gone, which none here is.
            let _ = showing.play(model, id, passed);
            if shows {
                let time = showing.time;
                let back = &self.back.0;
                (showing.reel).show(model, id, time, self.runner.as_ref(), back);
            }
            turn.heard
                .extend(showing.hear(model, id, layer, &ear, passed));
        }
        wanted.extend(loaded.iter().map(|video| Rc::clone(&video.content)));
        self.show_players(model, &roots, loaded, displays);
        self.films.keep(&wanted);
        turn
    }

    /// Has the picture of each player decoded that is on a display which shows, once for
    /// all of them.
    fn show_players(
        &mut self,
        model: &DataModel,
        roots: &[Option<InstanceId>],
        loaded: Vec<VideoLoaded>,
        displays: BTreeMap<InstanceId, InstanceId>,
    ) {
        let pictures = Pictures::of(model);
        let has = |id: InstanceId, content: &Rc<str>| {
            let of = loaded.iter().find(|video| video.player == id);
            of.is_some_and(|video| video.at.is_some() && video.content == *content)
        };
        self.players.retain(|id, player| {
            let stays = has(*id, &player.content);
            if !stays {
                pictures.remove(*id);
            }
            stays
        });
        let seen: HashSet<InstanceId> = displays
            .iter()
            .filter(|(display, _)| matches!(layer_of(model, **display, roots), Some((_, true))))
            .map(|(_, player)| *player)
            .collect();
        pictures.show_on(displays);
        for VideoLoaded {
            player: id,
            content,
            at,
        } in loaded
        {
            let (true, Some(at)) = (seen.contains(&id), at) else {
                continue;
            };
            let Some((film, _)) = self.films.get(&content) else {
                continue;
            };
            let made = &mut self.made;
            let player = self.players.entry(id).or_insert_with(|| {
                *made += 1;
                Player {
                    content,
                    reel: Reel::new(*made << 32, Some(film)),
                }
            });
            (player.reel).show(model, id, at, self.runner.as_ref(), &self.back.0);
        }
    }
}
