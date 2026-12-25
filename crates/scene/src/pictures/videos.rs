//! The pictures videos show, given to the renderer as they change.

use std::collections::HashMap;
use std::rc::Rc;

use placewright_core::video::{name_of, Pictures};
use placewright_core::{DataModel, InstanceId};
use placewright_render::{LiveImage, Renderer};

struct Shown {
    live: LiveImage,
    /// Which picture the renderer was last given.
    serial: u64,
}

#[derive(Default)]
pub(super) struct Videos {
    now: Rc<Pictures>,
    shown: HashMap<InstanceId, Shown>,
}

impl Videos {
    pub(super) fn follow(&mut self, model: &DataModel) {
        self.now = Pictures::of(model);
    }

    /// Gives the renderer each picture that is another than it has.
    pub(super) fn deliver(&mut self, renderer: &mut dyn Renderer) {
        let now = self.now.all();
        self.shown.retain(|id, _| {
            let stays = now.iter().any(|(shown, _)| shown == id);
            if !stays {
                renderer.forget(&name_of(*id));
            }
            stays
        });
        for (id, picture) in now {
            let anew = || Shown {
                live: LiveImage::new(None, picture.size),
                serial: 0,
            };
            let shown = self.shown.entry(id).or_insert_with(anew);
            if shown.live.size() != picture.size {
                *shown = anew();
            }
            if shown.serial != picture.serial {
                let patches = shown.live.film(&picture.rgba);
                renderer.patch_image(&name_of(id), &shown.live, &patches);
                shown.serial = picture.serial;
            }
        }
    }
}
