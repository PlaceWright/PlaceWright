//! What the crates share about a `VideoFrame`: how it is played and stopped, which of its
//! properties each side finds out for itself, and the picture each shows now.
//!
//! See `.claude/docs/design/video.md`.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::{DataModel, Error, InstanceId, Value};

pub const CLASS: &str = "VideoFrame";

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
    class == CLASS
        && match property {
            "IsLoaded" | "TimeLength" | "Resolution" => true,
            "Playing" | "TimePosition" => !fresh,
            _ => false,
        }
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

/// The picture each video of a tree shows now.
#[derive(Debug, Default)]
pub struct Pictures {
    all: RefCell<BTreeMap<InstanceId, Rc<Picture>>>,
    serial: Cell<u64>,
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
        self.all.borrow_mut().insert(id, Rc::new(picture));
    }

    pub fn remove(&self, id: InstanceId) {
        self.all.borrow_mut().remove(&id);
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
