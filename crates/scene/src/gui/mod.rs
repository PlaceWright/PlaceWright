//! The interface as the renderer draws it: each layer of a [`Gui`] turned into quads,
//! kept until something in it looks different, and the atlas its letters lie in.
//!
//! See `.claude/docs/design/gui.md`.

mod atlas;
mod brush;
mod look;

use std::collections::HashMap;
use std::rc::Rc;

use placewright_core::InstanceId;
use placewright_gui::{Gui, Where};
use placewright_render::{GuiLayer, GuiPlace, GuiShapes, Lighting, Renderer};

use crate::pictures::images::ImageFeed;
use crate::viewports::Shown;
use atlas::Atlas;
use brush::Brush;

/// The sides of the atlas's texture, at first and at most.
const ATLAS: u32 = 1024;
const ATLAS_MOST: u32 = 4096;

/// A layer as it was last painted.
struct Held {
    version: u64,
    /// The images that had come then, if one it shows had not.
    waits: Option<u64>,
    shapes: Rc<GuiShapes>,
    /// The `ViewportFrame`s in it that show.
    views: Vec<Shown>,
}

/// Paints the interface.
pub struct GuiPainter {
    atlas: Atlas,
    held: HashMap<InstanceId, Held>,
    /// The display's scale they were painted for.
    scale: f32,
    painted: usize,
}

impl Default for GuiPainter {
    fn default() -> Self {
        GuiPainter::new()
    }
}

/// The light of the world on a GUI that hangs in it.
fn daylight(lighting: &Lighting) -> [f32; 3] {
    let up = ((lighting.sun_direction[1] + 0.1) / 0.3).clamp(0.0, 1.0);
    let sun = up * lighting.brightness.clamp(0.0, 1.0);
    let ambient = lighting.outdoor_ambient;
    [ambient.r, ambient.g, ambient.b].map(|channel| (channel + sun).min(1.0))
}

impl GuiPainter {
    pub fn new() -> GuiPainter {
        GuiPainter {
            atlas: Atlas::new(ATLAS),
            held: HashMap::new(),
            scale: 1.0,
            painted: 0,
        }
    }

    /// How many layers have been painted anew in all.
    pub fn painted(&self) -> usize {
        self.painted
    }

    /// The interface as it was last laid out, to go in a frame. Images it shows are
    /// asked for from `images`; a layer that waits for one is painted again when it has
    /// come. Give the renderer the letters with [`deliver`](Self::deliver) before it
    /// draws the frame.
    pub fn paint(
        &mut self,
        gui: &mut Gui,
        images: &mut ImageFeed,
        lighting: &Lighting,
    ) -> Vec<GuiLayer> {
        let mut layers = self.paint_once(gui, images, lighting);
        // With no room left for a letter all is painted again in a larger atlas, or, in
        // the largest, in one without the letters no longer shown.
        while self.atlas.full {
            let last = self.atlas.size >= ATLAS_MOST;
            self.atlas = Atlas::new((self.atlas.size * 2).min(ATLAS_MOST));
            self.held.clear();
            layers = self.paint_once(gui, images, lighting);
            if last {
                self.atlas.full = false;
            }
        }
        layers
    }

    fn paint_once(
        &mut self,
        gui: &mut Gui,
        images: &mut ImageFeed,
        lighting: &Lighting,
    ) -> Vec<GuiLayer> {
        let light = daylight(lighting);
        let looks = gui.layers();
        let scale = gui.scale;
        if self.scale != scale {
            self.scale = scale;
            self.held.clear();
        }
        // Painting reads the interface and draws letters with its fonts, both at once.
        let mut fonts = std::mem::take(&mut gui.fonts);
        self.held
            .retain(|id, _| looks.iter().any(|layer| layer.id == *id));
        let mut layers = Vec::with_capacity(looks.len());
        for layer in looks {
            // What is laid out in the interface's pixels is painted in the window's, so
            // that it is sharp at any scale.
            let by = if layer.on_screen { scale } else { 1.0 };
            let place = match layer.place {
                Where::Screen { offset } => GuiPlace::Screen {
                    offset: if by == 1.0 {
                        offset
                    } else {
                        offset.map(|n| (n * by).round())
                    },
                },
                Where::World {
                    origin,
                    right,
                    down,
                    on_top,
                } => GuiPlace::World {
                    origin,
                    right: right.map(|n| n / by),
                    down: down.map(|n| n / by),
                    on_top,
                    light: light.map(|light| {
                        let influence = layer.light_influence.clamp(0.0, 1.0);
                        (1.0 + (light - 1.0) * influence) * layer.brightness.max(0.0)
                    }),
                },
                Where::Nowhere => continue,
            };
            let current = self.held.get(&layer.id).filter(|held| {
                held.version == layer.version && held.waits.is_none_or(|came| came == images.came())
            });
            let shapes = match current {
                Some(held) => held.shapes.clone(),
                None => {
                    self.painted += 1;
                    let steps = gui.steps(layer.index);
                    let mut brush = Brush {
                        gui,
                        by,
                        fonts: &mut fonts,
                        images,
                        atlas: &mut self.atlas,
                        levels: vec![Vec::new()],
                        done: Vec::new(),
                        groups: Vec::new(),
                        gradients: Vec::new(),
                        views: Vec::new(),
                        loaded: Vec::new(),
                        waits: false,
                    };
                    for step in steps.iter() {
                        brush.step(*step);
                    }
                    let waits = brush.waits;
                    let views = std::mem::take(&mut brush.views);
                    let loaded = std::mem::take(&mut brush.loaded);
                    let shapes = Rc::new(brush.finish());
                    for id in loaded {
                        gui.note_loaded(id);
                    }
                    self.held.insert(
                        layer.id,
                        Held {
                            version: layer.version,
                            waits: waits.then(|| images.came()),
                            shapes: shapes.clone(),
                            views,
                        },
                    );
                    shapes
                }
            };
            if !shapes.main.is_empty() {
                layers.push(GuiLayer { place, shapes });
            }
        }
        gui.fonts = fonts;
        layers
    }

    /// The `ViewportFrame`s in the interface as it was last painted, whose
    /// [pictures](crate::viewports) the frame is to hold too.
    pub fn views(&self) -> Vec<Shown> {
        let mut views: Vec<Shown> = self
            .held
            .values()
            .flat_map(|held| held.views.clone())
            .collect();
        views.sort_by_key(|view| view.id);
        views
    }

    /// Gives the renderer the letters first drawn since the last call.
    pub fn deliver(&mut self, renderer: &mut dyn Renderer) {
        for patch in self.atlas.patches.drain(..) {
            let [width, height] = patch.size;
            renderer.set_gui_glyphs(
                [self.atlas.size; 2],
                patch.at,
                width,
                height,
                &patch.coverage,
            );
        }
    }
}
