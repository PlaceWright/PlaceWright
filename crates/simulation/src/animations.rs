//! The animations of a game's own, by asset id: read from its pack as something first
//! names each, on a game server and on a client alike.
//!
//! A pack holds an animation as a clip's text, which the engine's own are, or as the
//! instances of a `KeyframeSequence` or a `CurveAnimation` in a tree of their own, which
//! `placewright_place::pack_animation` writes.

use std::rc::Rc;

use placewright_core::{ClassDb, DataModel, InstanceId};
use placewright_pack::Loader;
use placewright_replication::snapshot;
use placewright_rig::{find_animation, read_clip, Clip};
use placewright_script::{AnimationAsset, Runtime};

/// What a clip's text starts with.
const CLIP_TEXT: &[u8] = b"placewright-animation";

/// Reads an animation as a pack holds it.
pub fn read(bytes: &[u8], classes: &Rc<ClassDb>) -> Result<AnimationAsset, String> {
    if bytes.starts_with(CLIP_TEXT) {
        let text = std::str::from_utf8(bytes).map_err(|_| "it is not text".to_owned())?;
        let clip = Clip::parse(text).map_err(|error| error.to_string())?;
        return Ok(AnimationAsset { clip, tree: None });
    }
    let (model, instance) = read_tree(bytes, classes)?;
    let (clip, _) = read_clip(&model, instance);
    // The instances are made again each time a script asks for them, which few do.
    let (bytes, classes) = (Rc::<[u8]>::from(bytes), Rc::clone(classes));
    Ok(AnimationAsset {
        clip,
        tree: Some(Rc::new(move || read_tree(&bytes, &classes).ok())),
    })
}

fn read_tree(bytes: &[u8], classes: &Rc<ClassDb>) -> Result<(DataModel, InstanceId), String> {
    let decode_other = Some(placewright_classdata::wire::decode_other as _);
    let model = snapshot::read_place(bytes, classes, decode_other)?;
    let instance =
        find_animation(&model, model.root()).ok_or("it holds no animation".to_owned())?;
    Ok((model, instance))
}

/// Brings a runtime the animations its scripts name.
#[derive(Default)]
pub struct AnimationFeed {
    loader: Option<Loader>,
}

impl AnimationFeed {
    /// Takes animations from a loader over the game's pack.
    pub fn new(loader: Loader) -> AnimationFeed {
        AnimationFeed {
            loader: Some(loader),
        }
    }

    /// Asks for the animations first named since the last call and hands over those
    /// that have come. `now` is the host's clock in seconds. With no pack, there are
    /// none but the engine's own.
    pub fn run(&mut self, runtime: &Runtime, now: f64) {
        let wanted = runtime.take_wanted_animations();
        let Some(loader) = &mut self.loader else {
            for id in wanted {
                let none = "the game has no file for it".to_owned();
                runtime.animation_loaded(&id, Err(none));
            }
            return;
        };
        for id in wanted {
            loader.request(&id);
        }
        for loaded in loader.poll(now) {
            let classes = Rc::clone(runtime.model().borrow().class_db());
            let animation = loaded
                .result
                .map_err(|error| error.to_string())
                .and_then(|bytes| read(&bytes, &classes));
            runtime.animation_loaded(&loaded.id, animation);
        }
    }
}
