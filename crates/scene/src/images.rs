//! The images a picture names, fetched from the game's pack as they are first named
//! and given to the renderer as they arrive.
//!
//! Until an image has come, a surface that names it is not drawn, so a part shows its
//! own colour, and a sky face shows the clear colour: parts appear plain and fill in,
//! as they do on Roblox while textures load.

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use placewright_pack::{image, Loaded, Loader};
use placewright_render::{Block, Frame, Image, Lighting, Renderer, Terrain};

/// Feeds a renderer the images its pictures name.
///
/// Decoding an image and handing it to the renderer each take a while for a large
/// one, so a host that must not hold up a frame does both under a budget of its own
/// clock, with [`poll_within`](ImageFeed::poll_within) and
/// [`deliver_within`](ImageFeed::deliver_within); what is left waits for the next.
pub struct ImageFeed {
    loader: Loader,
    asked: HashSet<Rc<str>>,
    /// What has come and is not yet decoded, in the order it came.
    arrived: VecDeque<Loaded>,
    ready: VecDeque<(String, Image)>,
    /// The width and height of each image that has come.
    sizes: HashMap<Rc<str>, [u32; 2]>,
}

impl ImageFeed {
    /// Takes images from a loader over the game's pack.
    pub fn new(loader: Loader) -> ImageFeed {
        ImageFeed {
            loader,
            asked: HashSet::new(),
            arrived: VecDeque::new(),
            ready: VecDeque::new(),
            sizes: HashMap::new(),
        }
    }

    /// Asks for every image the blocks and the lighting name that has not been
    /// asked for before.
    pub fn want(&mut self, blocks: &[Block], lighting: &Lighting) {
        let surfaces = blocks
            .iter()
            .flat_map(|block| &block.surfaces)
            .map(|surface| &surface.image);
        let sky = lighting.sky.iter().flat_map(|sky| {
            [
                &sky.back, &sky.down, &sky.front, &sky.left, &sky.right, &sky.up, &sky.sun,
                &sky.moon,
            ]
            .into_iter()
            .flatten()
        });
        for name in surfaces.chain(sky) {
            if !self.asked.contains(name) {
                self.asked.insert(name.clone());
                self.loader.request(name);
            }
        }
    }

    /// Asks for the images of each material some of the terrain's ground is made of,
    /// that have not been asked for before.
    pub fn want_terrain(&mut self, terrain: Option<&Terrain>) {
        let Some(terrain) = terrain else {
            return;
        };
        let used = terrain.mesh.used_materials();
        let wanted = terrain
            .materials
            .iter()
            .zip(used)
            .filter(|(_, used)| *used)
            .flat_map(|(material, _)| material.images());
        for name in wanted {
            if !self.asked.contains(name) {
                self.asked.insert(name.clone());
                self.loader.request(name);
            }
        }
    }

    /// Asks for every image a frame names: its blocks', its sky's and its terrain's.
    pub fn want_frame(&mut self, frame: &Frame) {
        self.want(&frame.blocks, &frame.lighting);
        self.want_terrain(frame.terrain.as_ref());
    }

    /// How large an image is, for what cuts or fits it, once it has come. Asks for one
    /// that has not been asked for before.
    pub fn size_of(&mut self, name: &Rc<str>) -> Option<[u32; 2]> {
        let size = self.sizes.get(name).copied();
        if size.is_none() && self.asked.insert(name.clone()) {
            self.loader.request(name);
        }
        size
    }

    /// How many images have come in all.
    pub fn came(&self) -> u64 {
        self.sizes.len() as u64
    }

    /// Takes what has come and decodes it, keeping each image until
    /// [`deliver`](Self::deliver). `now` is the host's clock in seconds. Returns a
    /// warning for each image that cannot be had.
    pub fn poll(&mut self, now: f64) -> Vec<String> {
        self.poll_within(now, &mut || true)
    }

    /// As [`poll`](Self::poll), decoding the images that have come for as long as
    /// `more` says so, asked before each. The rest wait for the next call.
    pub fn poll_within(&mut self, now: f64, more: &mut dyn FnMut() -> bool) -> Vec<String> {
        self.arrived.extend(self.loader.poll(now));
        let mut warnings = Vec::new();
        while !self.arrived.is_empty() && more() {
            let Some(loaded) = self.arrived.pop_front() else {
                break;
            };
            let image = loaded
                .result
                .map_err(|error| error.to_string())
                .and_then(|bytes| {
                    let decoded = image::decode_png(&bytes)?;
                    Image::new(decoded.width, decoded.height, decoded.rgba)
                        .ok_or_else(|| "its pixels do not fill it".to_owned())
                });
            match image {
                Ok(image) => {
                    let size = [image.width(), image.height()];
                    self.sizes.insert(loaded.id.as_str().into(), size);
                    self.ready.push_back((loaded.id, image));
                }
                Err(error) => {
                    warnings.push(format!("cannot load the image `{}`: {error}", loaded.id))
                }
            }
        }
        warnings
    }

    /// Gives the renderer every image that has come.
    pub fn deliver(&mut self, renderer: &mut dyn Renderer) {
        self.deliver_within(renderer, &mut || true);
    }

    /// As [`deliver`](Self::deliver), giving images for as long as `more` says so,
    /// asked before each. The rest wait for the next call.
    pub fn deliver_within(&mut self, renderer: &mut dyn Renderer, more: &mut dyn FnMut() -> bool) {
        while !self.ready.is_empty() && more() {
            if let Some((name, image)) = self.ready.pop_front() {
                renderer.set_image(&name, &image);
            }
        }
    }

    /// How many images have come, are decoded and wait for [`deliver`](Self::deliver).
    pub fn ready(&self) -> usize {
        self.ready.len()
    }

    /// How many images are asked for and are not yet decoded: those still to come
    /// and those that have come and wait for [`poll_within`](Self::poll_within).
    pub fn pending(&self) -> usize {
        self.loader.pending() + self.arrived.len()
    }

    /// How many images have been asked for in all.
    pub fn asked(&self) -> usize {
        self.asked.len()
    }
}
