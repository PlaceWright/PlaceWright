//! The images a picture names, fetched from the game's pack as they are first named
//! and given to the renderer as they arrive.
//!
//! Until an image has come, a surface that names it is not drawn, so a part shows its
//! own colour, and a sky face shows the clear colour: parts appear plain and fill in,
//! as they do on Roblox while textures load.

use std::collections::HashSet;
use std::rc::Rc;

use placewright_pack::{image, Loader};
use placewright_render::{Block, Frame, Image, Lighting, Renderer, Terrain};

/// Feeds a renderer the images its pictures name.
pub struct ImageFeed {
    loader: Loader,
    asked: HashSet<Rc<str>>,
    ready: Vec<(String, Image)>,
}

impl ImageFeed {
    /// Takes images from a loader over the game's pack.
    pub fn new(loader: Loader) -> ImageFeed {
        ImageFeed {
            loader,
            asked: HashSet::new(),
            ready: Vec::new(),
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

    /// Takes what has come, keeping each image until [`deliver`](Self::deliver).
    /// `now` is the host's clock in seconds. Returns a warning for each image that
    /// cannot be had.
    pub fn poll(&mut self, now: f64) -> Vec<String> {
        let mut warnings = Vec::new();
        for loaded in self.loader.poll(now) {
            let image = loaded
                .result
                .map_err(|error| error.to_string())
                .and_then(|bytes| {
                    let decoded = image::decode_png(&bytes)?;
                    Image::new(decoded.width, decoded.height, decoded.rgba)
                        .ok_or_else(|| "its pixels do not fill it".to_owned())
                });
            match image {
                Ok(image) => self.ready.push((loaded.id, image)),
                Err(error) => {
                    warnings.push(format!("cannot load the image `{}`: {error}", loaded.id))
                }
            }
        }
        warnings
    }

    /// Gives the renderer every image that has come.
    pub fn deliver(&mut self, renderer: &mut dyn Renderer) {
        for (name, image) in self.ready.drain(..) {
            renderer.set_image(&name, &image);
        }
    }

    /// How many images have come and wait for [`deliver`](Self::deliver).
    pub fn ready(&self) -> usize {
        self.ready.len()
    }

    /// How many images are asked for and have not yet come.
    pub fn pending(&self) -> usize {
        self.loader.pending()
    }
}
