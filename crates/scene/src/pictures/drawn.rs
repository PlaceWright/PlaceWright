//! The images scripts draw on, given to the renderer: whole when first named, and from
//! then on what changed of each, so a small change to a large image stays cheap.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use placewright_core::made::Made;
use placewright_render::{Image, LiveImage, MapKind, Renderer};

/// One of them as the renderer holds it in one way.
struct Shown {
    live: LiveImage,
    /// The canvas's count when the renderer was last given it; 0 for not yet.
    serial: u64,
}

/// The images of a game's tree that have been named, as anything but a mesh.
#[derive(Default)]
pub(super) struct Drawn {
    shown: HashMap<(Rc<str>, Option<MapKind>), Shown>,
    /// Those the sky or the ground shows, which are given whole at each change: each is
    /// made into something else there.
    whole: HashSet<Rc<str>>,
}

impl Drawn {
    /// Wants an image, over a mesh as `kind`. Gives its size, or `None` if no script
    /// draws on one of this name any more.
    pub(super) fn want(
        &mut self,
        game: &Made,
        name: &Rc<str>,
        kind: Option<MapKind>,
    ) -> Option<[u32; 2]> {
        let size = game.canvas(name)?.size();
        let key = (Rc::clone(name), kind);
        self.shown.entry(key).or_insert_with(|| Shown {
            live: LiveImage::new(kind, size),
            serial: 0,
        });
        Some(size)
    }

    /// Has an image given whole from now on.
    pub(super) fn want_whole(&mut self, name: &Rc<str>) {
        if self.whole.insert(Rc::clone(name)) {
            if let Some(shown) = self.shown.get_mut(&(Rc::clone(name), None)) {
                shown.serial = 0;
            }
        }
    }

    /// Whether the image is wanted in some way.
    pub(super) fn has(&self, name: &str) -> bool {
        self.shown.keys().any(|(of, _)| &**of == name)
    }

    pub(super) fn names(&self) -> impl Iterator<Item = &Rc<str>> {
        self.shown.keys().map(|(name, _)| name)
    }

    pub(super) fn forget(&mut self, name: &str) {
        self.shown.retain(|(of, _), _| &**of != name);
        self.whole.remove(name);
    }

    /// Gives the renderer what has changed.
    pub(super) fn deliver(&mut self, game: &Made, renderer: &mut dyn Renderer) {
        for ((name, kind), shown) in &mut self.shown {
            let Some(canvas) = game.canvas(name) else {
                continue;
            };
            let now = canvas.serial();
            if shown.serial == now {
                continue;
            }
            let rgba = canvas.rgba();
            if kind.is_none() && self.whole.contains(name) {
                let [width, height] = canvas.size();
                if let Some(image) = Image::new(width, height, rgba.clone()) {
                    renderer.set_image(name, &image);
                }
            } else {
                let areas = match shown.serial {
                    0 => vec![canvas.area()],
                    last => canvas.since(last),
                };
                for area in areas {
                    let patches = shown.live.patch(&rgba, area.at, area.size);
                    renderer.patch_image(name, &shown.live, &patches);
                }
            }
            shown.serial = now;
        }
    }
}
