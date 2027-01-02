//! What the crates share about videos: how a `VideoFrame` is played and stopped, which
//! properties of it and of a `VideoPlayer` each side finds out for itself, the picture
//! each shows now, and which `VideoDisplay` shows whose.
//!
//! See `.claude/docs/design/video.md`.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::{DataModel, Error, InstanceId, Value};

pub const CLASS: &str = "VideoFrame";
pub const PLAYER: &str = "VideoPlayer";
pub const DISPLAY: &str = "VideoDisplay";

/// Its signals. Each gives the content id of the video, as text.
pub const LOADED: &str = "Loaded";
pub const PLAYED: &str = "Played";
pub const PAUSED: &str = "Paused";
pub const ENDED: &str = "Ended";
pub const DID_LOOP: &str = "DidLoop";

/// Whether a property of a class is one of a video that no client is told as it changes.
/// `fresh` is for an instance the client is only now told of: it has what the place has
/// it play, and from where, and goes on from there by itself.
pub fn is_of_this_side(class: &str, property: &str, fresh: bool) -> bool {
    match property {
        "IsLoaded" | "TimeLength" | "Resolution" => class == CLASS || class == PLAYER,
        "Playing" => class == CLASS && !fresh,
        // What the server did to a player crosses as its cue.
        "IsPlaying" => class == PLAYER && !fresh,
        "TimePosition" => (class == CLASS || class == PLAYER) && !fresh,
        _ => false,
    }
}

/// Whether a property of a class is of one playing of a video, and so no copy's.
pub fn is_of_one_playing(class: &str, property: &str) -> bool {
    class == PLAYER
        && matches!(
            property,
            "IsLoaded" | "IsPlaying" | "TimeLength" | "Resolution"
        )
}

/// The name the host's output has the sound of a video under.
pub fn sound_of(content: &str) -> String {
    format!("video {content}")
}

/// What is known of a video that can be played.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Facts {
    pub seconds: f64,
    pub size: [u32; 2],
    /// Whether it has sound.
    pub sounds: bool,
}

/// The name of a video in the list a server's pack has of how long each sound is.
pub fn listed(content: &str, size: [u32; 2]) -> String {
    format!("video {} {} {content}", size[0], size[1])
}

/// The video a name in that list is of, and its size, if it is a video's.
pub fn from_list(name: &str) -> Option<(&str, [u32; 2])> {
    let mut words = name.strip_prefix("video ")?.splitn(3, ' ');
    let mut side = || words.next()?.parse().ok();
    let size = [side()?, side()?];
    Some((words.next()?, size))
}

/// Whether the last `Played` or `Paused` of a video was a `Played`.
#[derive(Default)]
struct Told(Cell<bool>);

/// The content id of the video it is to show, or none.
pub fn content(model: &DataModel, id: InstanceId) -> Option<Rc<str>> {
    let content = model.read(id).content("VideoContent");
    content.filter(|content| !content.is_empty())
}

/// Fires a signal of a video's.
pub fn fire(model: &mut DataModel, id: InstanceId, signal: &str) {
    let content = content(model, id).unwrap_or_else(|| "".into());
    model.fire_named(id, signal, &[Value::String(content)]);
}

/// `VideoFrame:Play()`: has it play from its `TimePosition`.
pub fn play(model: &mut DataModel, id: InstanceId) -> Result<(), Error> {
    model.set(id, "Playing", Value::Bool(true))?;
    tell(model, id)
}

/// `VideoFrame:Pause()`: has it stop where it is.
pub fn pause(model: &mut DataModel, id: InstanceId) -> Result<(), Error> {
    model.set(id, "Playing", Value::Bool(false))?;
    tell(model, id)
}

/// Fires `Played` or `Paused` if `Playing` is not what it was when this last looked. Who
/// sets `Playing` calls it; a client looks once a frame for what nobody told of.
pub fn tell(model: &mut DataModel, id: InstanceId) -> Result<(), Error> {
    let playing = model.read(id).flag("Playing", false);
    let told = model.attached::<Told>(id)?;
    if told.0.replace(playing) != playing {
        fire(model, id, if playing { PLAYED } else { PAUSED });
    }
    Ok(())
}

/// Stops a video that has come to its end, which `Ended` tells and not `Paused`.
pub fn end(model: &mut DataModel, id: InstanceId) -> Result<(), Error> {
    model.attached::<Told>(id)?.0.set(false);
    model.set(id, "Playing", Value::Bool(false))?;
    fire(model, id, ENDED);
    Ok(())
}

/// The name the renderer has a video's picture under.
pub fn name_of(id: InstanceId) -> Rc<str> {
    format!("video {id:?}").into()
}

/// A picture of a video: rows from the top of red, green, blue and alpha.
#[derive(Debug)]
pub struct Picture {
    pub size: [u32; 2],
    pub rgba: Vec<u8>,
    /// Counts up by one for each picture of any video.
    pub serial: u64,
}

/// The picture each video of a tree shows now, and which `VideoPlayer` each `VideoDisplay`
/// shows the picture of.
#[derive(Debug, Default)]
pub struct Pictures {
    all: RefCell<BTreeMap<InstanceId, Rc<Picture>>>,
    serial: Cell<u64>,
    displays: RefCell<BTreeMap<InstanceId, InstanceId>>,
    /// Counts the times a display came to be drawn another way.
    changes: Cell<u64>,
}

impl Pictures {
    /// Those of a tree.
    pub fn of(model: &DataModel) -> Rc<Pictures> {
        model.attached(model.root()).unwrap_or_default()
    }

    pub fn put(&self, id: InstanceId, size: [u32; 2], rgba: Vec<u8>) {
        self.serial.set(self.serial.get() + 1);
        let serial = self.serial.get();
        let picture = Picture { size, rgba, serial };
        let was = self.all.borrow_mut().insert(id, Rc::new(picture));
        if was.is_none_or(|was| was.size != size) {
            self.changed();
        }
    }

    pub fn remove(&self, id: InstanceId) {
        if self.all.borrow_mut().remove(&id).is_some() {
            self.changed();
        }
    }

    fn changed(&self) {
        self.changes.set(self.changes.get() + 1);
    }

    /// Says which player each display shows.
    pub fn show_on(&self, displays: BTreeMap<InstanceId, InstanceId>) {
        if *self.displays.borrow() != displays {
            self.displays.replace(displays);
            self.changed();
        }
    }

    /// The name and the size of the picture on a display, if there is one.
    pub fn on(&self, display: InstanceId) -> Option<(Rc<str>, [u32; 2])> {
        let player = *self.displays.borrow().get(&display)?;
        Some((name_of(player), self.get(player)?.size))
    }

    /// Another number each time a display has another player, or a picture of another size,
    /// or none.
    pub fn changes(&self) -> u64 {
        self.changes.get()
    }

    pub fn get(&self, id: InstanceId) -> Option<Rc<Picture>> {
        self.all.borrow().get(&id).cloned()
    }

    /// All of them as they are now.
    pub fn all(&self) -> Vec<(InstanceId, Rc<Picture>)> {
        let all = self.all.borrow();
        all.iter()
            .map(|(id, shown)| (*id, Rc::clone(shown)))
            .collect()
    }
}
