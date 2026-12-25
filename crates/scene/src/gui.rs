//! The interface as the renderer draws it: each layer of a [`Gui`] turned into quads,
//! kept until something in it looks different, and the atlas its letters lie in.
//!
//! See `.claude/docs/design/gui.md`.

use std::collections::HashMap;
use std::rc::Rc;

use placewright_core::InstanceId;
use placewright_gui::{
    turn, Colour, Gradient, Gui, ImageStyle, Kind, Look, State, Step, Stroke, Where,
};
use placewright_render::{
    GuiGradient, GuiGradientShape, GuiGradientTile, GuiGroup, GuiJoin, GuiLayer, GuiPaint,
    GuiPlace, GuiQuad, GuiShapes, Lighting, Renderer,
};
use placewright_text::{Fonts, GlyphKey, RectKind};

use crate::pictures::images::ImageFeed;
use crate::viewports::{name_of, Shown};

/// The sides of the atlas's texture, at first and at most.
const ATLAS: u32 = 1024;
const ATLAS_MOST: u32 = 4096;
/// How much of its colour a button keeps under the pointer, and pressed.
const HOVERED: f32 = 0.8;
const PRESSED: f32 = 0.65;
/// How wide `TextStrokeColor3` is round the letters.
const TEXT_STROKE: f32 = 1.0;
/// The widest outline whose overlaps between letters do not show.
const THIN: f32 = 1.5;
/// What lies over the letters selected in a text box.
const SELECTED: [f32; 4] = [0.0, 0.47, 1.0, 0.4];

/// Where a glyph's picture lies in the atlas and round its pen.
#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    at: [u32; 2],
    left: f32,
    top: f32,
    size: [u32; 2],
}

/// A row of the atlas.
struct Shelf {
    y: u32,
    height: u32,
    used: u32,
}

/// A picture the renderer has not been given.
struct Patch {
    at: [u32; 2],
    size: [u32; 2],
    coverage: Vec<u8>,
}

/// The pictures of the letters drawn so far, packed into one texture.
struct Atlas {
    size: u32,
    shelves: Vec<Shelf>,
    slots: HashMap<GlyphKey, Slot>,
    patches: Vec<Patch>,
    /// Whether a letter found no room.
    full: bool,
}

impl Atlas {
    fn new(size: u32) -> Atlas {
        Atlas {
            size,
            shelves: Vec::new(),
            slots: HashMap::new(),
            patches: Vec::new(),
            full: false,
        }
    }

    fn room(&mut self, [width, height]: [u32; 2]) -> Option<[u32; 2]> {
        let fits = |shelf: &&mut Shelf| {
            height <= shelf.height
                && shelf.height <= height + height / 4 + 2
                && shelf.used + width <= self.size
        };
        if let Some(shelf) = self.shelves.iter_mut().find(fits) {
            let at = [shelf.used, shelf.y];
            shelf.used += width;
            return Some(at);
        }
        let y = self
            .shelves
            .last()
            .map_or(0, |shelf| shelf.y + shelf.height);
        if y + height > self.size || width > self.size {
            return None;
        }
        self.shelves.push(Shelf {
            y,
            height,
            used: width,
        });
        Some([0, y])
    }

    fn slot(&mut self, fonts: &mut Fonts, key: GlyphKey) -> Slot {
        if let Some(slot) = self.slots.get(&key) {
            return *slot;
        }
        let image = fonts.raster(&key);
        let mut slot = Slot {
            left: image.left as f32,
            top: image.top as f32,
            ..Slot::default()
        };
        if image.width > 0 && image.height > 0 {
            // A clear texel all round, so that no letter shows in another's edge.
            let size = [image.width + 2, image.height + 2];
            let Some(at) = self.room(size) else {
                self.full = true;
                return Slot::default();
            };
            let mut coverage = vec![0; (size[0] * size[1]) as usize];
            for (row, line) in image.coverage.chunks(image.width as usize).enumerate() {
                let start = (row + 1) * size[0] as usize + 1;
                coverage[start..start + line.len()].copy_from_slice(line);
            }
            self.patches.push(Patch { at, size, coverage });
            slot.at = [at[0] + 1, at[1] + 1];
            slot.size = [image.width, image.height];
        }
        self.slots.insert(key, slot);
        slot
    }
}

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
                        waits: false,
                    };
                    for step in steps.iter() {
                        brush.step(*step);
                    }
                    let waits = brush.waits;
                    let views = std::mem::take(&mut brush.views);
                    let shapes = Rc::new(brush.finish());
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

/// How the quads of one object lie: turned together about its middle.
#[derive(Clone, Copy)]
struct Lie {
    centre: [f32; 2],
    rotation: f32,
    clip: [f32; 4],
    gradient: Option<u32>,
}

impl Lie {
    fn quad(&self, edges: [f32; 4], colour: [f32; 4], paint: GuiPaint) -> GuiQuad {
        let mut quad = GuiQuad::filled(edges, colour);
        quad.centre = turn(quad.centre, self.centre, self.rotation);
        quad.rotation = self.rotation;
        quad.clip = self.clip;
        quad.gradient = self.gradient;
        quad.paint = paint;
        quad
    }
}

/// Paints one layer.
struct Brush<'a> {
    gui: &'a Gui,
    /// How many of the pixels it is painted in one that it was laid out in is.
    by: f32,
    fonts: &'a mut Fonts,
    images: &'a mut ImageFeed,
    atlas: &'a mut Atlas,
    /// The quads of the layer, and of each `CanvasGroup` being painted in it.
    levels: Vec<Vec<GuiQuad>>,
    /// The quads of the groups that are finished.
    done: Vec<GuiQuad>,
    groups: Vec<GuiGroup>,
    gradients: Vec<GuiGradient>,
    views: Vec<Shown>,
    waits: bool,
}

fn alpha(colour: Colour, transparency: f32) -> [f32; 4] {
    let [r, g, b] = colour;
    [r, g, b, 1.0 - transparency.clamp(0.0, 1.0)]
}

fn shown(colour: [f32; 4]) -> bool {
    colour[3] > 0.0
}

/// A box on whole pixels, unless it is turned.
fn edges_of(look: &Look) -> [f32; 4] {
    let [x, y] = look.place.position;
    let [w, h] = look.place.size;
    let edges = [x, y, x + w, y + h];
    if look.place.rotation % 360.0 == 0.0 {
        edges.map(f32::round)
    } else {
        edges
    }
}

fn shorter(size: [f32; 2]) -> f32 {
    size[0].min(size[1])
}

fn corners(look: &Look) -> [f32; 4] {
    let whole = shorter(look.place.size);
    match look.parts.corners {
        Some(corners) => corners.map(|corner| {
            corner
                .length(whole, look.place.scale)
                .min(whole / 2.0)
                .max(0.0)
        }),
        None => [0.0; 4],
    }
}

/// The clip of what an object itself draws inside its box.
fn own_clip(look: &Look) -> [f32; 4] {
    if look.object.clips {
        look.place.inner_clip
    } else {
        look.place.clip
    }
}

fn narrowed(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

/// A gradient over an object's box, turned with it: along it by its rotation, or round its
/// middle.
fn gradient_over(gradient: &Gradient, look: &Look) -> GuiGradient {
    let size = look.place.size;
    let angle = gradient.rotation.to_radians();
    let scale = gradient.scale.max(0.001);
    // How far it runs along its own way and across that.
    let (span, wide, shape) = match gradient.shape {
        1 => {
            let radius = (size[0] + size[1]) / 4.0 * scale;
            (radius, radius, GuiGradientShape::Round)
        }
        2 => (1.0, 1.0, GuiGradientShape::Sweep(scale.min(1.0))),
        3 => (
            size[0] / 2.0 * scale,
            size[1] / 2.0 * scale,
            GuiGradientShape::Round,
        ),
        // The whole of the box is covered whichever way it is turned.
        _ => (
            (size[0] * angle.cos().abs() + size[1] * angle.sin().abs()) * scale,
            1.0,
            GuiGradientShape::Line,
        ),
    };
    let (span, wide) = (span.max(1e-6), wide.max(1e-6));
    let (sin, cos) = (gradient.rotation + look.place.rotation)
        .to_radians()
        .sin_cos();
    let along = [cos / span, sin / span];
    let across = [-sin / wide, cos / wide];
    let centre = look.place.centre();
    let moved = turn(
        [gradient.offset[0] * size[0], gradient.offset[1] * size[1]],
        [0.0; 2],
        look.place.rotation,
    );
    let middle = [centre[0] + moved[0], centre[1] + moved[1]];
    GuiGradient {
        stops_colour: gradient.colours.clone(),
        stops_alpha: gradient.alphas.clone(),
        along,
        start: match shape {
            GuiGradientShape::Line => 0.5,
            _ => 0.0,
        } - along[0] * middle[0]
            - along[1] * middle[1],
        across: (across, -across[0] * middle[0] - across[1] * middle[1]),
        shape,
        tile: match gradient.tile {
            1 => GuiGradientTile::Repeat,
            2 => GuiGradientTile::Mirror,
            _ => GuiGradientTile::Clamp,
        },
    }
}

impl<'a> Brush<'a> {
    /// Draws a quad, and says whether any of it could show.
    fn push(&mut self, quad: GuiQuad) -> bool {
        let [left, top, right, bottom] = quad.clip;
        let shows = shown(quad.colour)
            && left < right
            && top < bottom
            && quad.half[0] > 0.0
            && quad.half[1] > 0.0;
        if let Some(level) = self.levels.last_mut().filter(|_| shows) {
            level.push(quad);
        }
        shows
    }

    /// An object with its place in the pixels it is painted in. Its words keep the
    /// layout's own.
    fn look(&self, index: usize) -> Option<Look<'a>> {
        let gui: &'a Gui = self.gui;
        let mut look = gui.look(index)?;
        let by = self.by;
        if by == 1.0 {
            return Some(look);
        }
        let place = &mut look.place;
        place.position = place.position.map(|n| n * by);
        place.size = place.size.map(|n| n * by);
        place.scale *= by;
        place.clip = place.clip.map(|n| n * by);
        place.inner_clip = place.inner_clip.map(|n| n * by);
        look.words_box = look.words_box.map(|n| n * by);
        if let Some(caret) = &mut look.caret {
            caret.bar = caret.bar.map(|bar| bar.map(|n| n * by));
            for selected in &mut caret.selected {
                *selected = selected.map(|n| n * by);
            }
        }
        Some(look)
    }

    fn step(&mut self, step: Step) {
        match step {
            Step::Open(_) => self.levels.push(Vec::new()),
            Step::Close(index) => {
                let quads = self.levels.pop().unwrap_or_default();
                if let Some(look) = self.look(index) {
                    self.group(&look, quads);
                }
            }
            Step::Object(index) => {
                if let Some(look) = self.look(index) {
                    self.object(&look);
                }
            }
            Step::Bars(index) => {
                if let Some(look) = self.look(index) {
                    let bars = self.gui.bars(index);
                    self.bars(&look, bars);
                }
            }
        }
    }

    fn finish(mut self) -> GuiShapes {
        let start = self.done.len() as u32;
        for level in self.levels {
            self.done.extend(level);
        }
        GuiShapes {
            main: start..self.done.len() as u32,
            quads: self.done,
            groups: self.groups,
            gradients: self.gradients,
        }
    }

    /// Keeps a gradient and says which it is.
    fn gradient(&mut self, gradient: Option<&Gradient>, look: &Look) -> Option<u32> {
        self.gradients.push(gradient_over(gradient?, look));
        Some(self.gradients.len() as u32 - 1)
    }

    /// Shows quads as one picture, faded.
    fn fade(&mut self, quads: Vec<GuiQuad>, alpha: f32, clip: [f32; 4]) {
        let none = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let around = quads.iter().fold(none, |around, quad| {
            // However it is turned, it reaches no farther than its corners.
            let reach = if quad.rotation == 0.0 {
                quad.half
            } else {
                [quad.half[0].hypot(quad.half[1]); 2]
            };
            [
                around[0].min(quad.centre[0] - reach[0]),
                around[1].min(quad.centre[1] - reach[1]),
                around[2].max(quad.centre[0] + reach[0]),
                around[3].max(quad.centre[1] + reach[1]),
            ]
        });
        let seen = narrowed(around, clip);
        let bounds = [
            seen[0].floor(),
            seen[1].floor(),
            seen[2].ceil(),
            seen[3].ceil(),
        ];
        if bounds[2] > bounds[0] && bounds[3] > bounds[1] {
            let paint = self.keep(quads, bounds);
            let mut quad = GuiQuad::filled(bounds, [1.0, 1.0, 1.0, alpha]);
            quad.paint = paint;
            quad.clip = clip;
            self.push(quad);
        }
    }

    /// Makes one picture of quads.
    fn keep(&mut self, quads: Vec<GuiQuad>, bounds: [f32; 4]) -> GuiPaint {
        let start = self.done.len() as u32;
        self.done.extend(quads);
        self.groups.push(GuiGroup {
            quads: start..self.done.len() as u32,
            bounds,
        });
        GuiPaint::Group(self.groups.len() as u32 - 1)
    }

    /// Shows what was painted in a `CanvasGroup` as one picture.
    fn group(&mut self, look: &Look, quads: Vec<GuiQuad>) {
        let place = look.place;
        let edges = edges_of(look);
        let turned = place.rotation % 360.0 != 0.0;
        let bounds = if turned {
            let [l, t, r, b] = edges;
            [[l, t], [r, t], [r, b], [l, b]]
                .map(|corner| turn(corner, place.centre(), place.rotation))
                .iter()
                .fold(
                    [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
                    |bounds, [x, y]| {
                        [
                            bounds[0].min(x.floor()),
                            bounds[1].min(y.floor()),
                            bounds[2].max(x.ceil()),
                            bounds[3].max(y.ceil()),
                        ]
                    },
                )
        } else {
            edges
        };
        if bounds[2] <= bounds[0] || bounds[3] <= bounds[1] {
            return;
        }
        let paint = self.keep(quads, bounds);
        let (colour, transparency) = look.object.group.unwrap_or(([1.0; 3], 0.0));
        let lie = Lie {
            centre: place.centre(),
            rotation: place.rotation,
            clip: place.clip,
            gradient: self.gradient(look.parts.gradient.as_deref(), look),
        };
        // Its own box, turned as it is, is a window on what was painted in it.
        let mut quad = lie.quad(edges, alpha(colour, transparency), paint);
        quad.corners = corners(look);
        self.push(quad);
        for stroke in &look.parts.strokes {
            self.outline(look, stroke, edges, false);
        }
    }

    fn object(&mut self, look: &Look) {
        let object = look.object;
        let edges = edges_of(look);
        let gradient = match object.kind {
            // The whole picture of a group is what its gradient colours.
            Kind::Canvas => None,
            _ => self.gradient(look.parts.gradient.as_deref(), look),
        };
        let lie = Lie {
            centre: look.place.centre(),
            rotation: look.place.rotation,
            clip: look.place.clip,
            gradient,
        };
        let mut fill = alpha(object.background, object.background_transparency);
        let dim = dimmed(look);
        for channel in &mut fill[..3] {
            *channel *= dim;
        }
        let solid = fill[3] >= 1.0 && gradient.is_none();
        let words_only = object.text.is_some();
        let outlines =
            |stroke: &&Stroke| object.kind != Kind::Canvas && (stroke.border || !words_only);
        if solid {
            for stroke in look.parts.strokes.iter().filter(outlines) {
                if stroke.position == 0 {
                    self.outline(look, stroke, edges, true);
                }
            }
        }
        // A border outside the fill starts under it, so that no gap shows; one over its
        // edge comes after it.
        let outside = object.border_mode == 0;
        if outside {
            self.border(look, &lie, edges, fill, solid);
        }
        let mut quad = lie.quad(edges, fill, GuiPaint::Solid);
        if object.kind != Kind::Canvas {
            quad.corners = corners(look);
        }
        self.push(quad);
        if !outside {
            self.border(look, &lie, edges, fill, false);
        }
        if let Some(image) = object.image.as_deref() {
            self.picture(look, image, &lie, edges, dim);
        }
        if let Some((colour, transparency)) = object.view {
            self.view(look, alpha(colour, transparency), &lie, edges);
        }
        self.words(look, &lie, edges);
        for stroke in look.parts.strokes.iter().filter(outlines) {
            if !solid || stroke.position != 0 {
                self.outline(look, stroke, edges, false);
            }
        }
    }

    /// `BorderSizePixel`'s border, which rounded corners do away with.
    fn border(&mut self, look: &Look, lie: &Lie, edges: [f32; 4], fill: [f32; 4], solid: bool) {
        let object = look.object;
        let width = (object.border_pixels * look.place.scale).round();
        if width <= 0.0 || look.parts.corners.is_some() || object.kind == Kind::Canvas {
            return;
        }
        let (from, to) = match object.border_mode {
            1 => (-width / 2.0, width / 2.0),
            2 => (-width, 0.0),
            _ => (0.0, width),
        };
        let mut quad = lie.quad(edges, alpha(object.border, 0.0), GuiPaint::Solid);
        quad.colour[3] = fill[3];
        quad.gradient = None;
        let under = if solid { 1.0 } else { 0.0 };
        quad.band = Some((from - under, to, GuiJoin::Mitre));
        self.push(quad);
    }

    /// A `UIStroke` round an object's box. One `under` a solid fill, drawn after it,
    /// reaches into it so that no gap shows between the two.
    fn outline(&mut self, look: &Look, stroke: &Stroke, edges: [f32; 4], under: bool) {
        let whole = shorter(look.place.size);
        let width = thickness(look, stroke);
        let offset = stroke.offset.length(whole, look.place.scale);
        let (from, to) = match stroke.position {
            1 => (-width / 2.0, width / 2.0),
            2 => (-width, 0.0),
            _ => (0.0, width),
        };
        let lie = Lie {
            centre: look.place.centre(),
            rotation: look.place.rotation,
            clip: look.place.clip,
            gradient: self.gradient(stroke.gradient.as_deref(), look),
        };
        let colour = alpha(stroke.colour, stroke.transparency);
        let mut quad = lie.quad(edges, colour, GuiPaint::Solid);
        quad.corners = corners(look);
        let inward = if under && offset == 0.0 { 1.0 } else { 0.0 };
        quad.band = Some((
            from + offset - inward,
            to + offset,
            match stroke.join {
                1 => GuiJoin::Bevel,
                2 => GuiJoin::Mitre,
                _ => GuiJoin::Round,
            },
        ));
        if width > 0.0 {
            self.push(quad);
        }
    }

    fn picture(&mut self, look: &Look, style: &ImageStyle, lie: &Lie, edges: [f32; 4], dim: f32) {
        let own = match look.state {
            State::Hover => style.hover.as_ref(),
            State::Press => style.pressed.as_ref().or(style.hover.as_ref()),
            State::Idle => None,
        };
        let Some(name) = own.or(style.image.as_ref()) else {
            return;
        };
        let Some(size) = self.images.size_of(name) else {
            self.waits = true;
            return;
        };
        let whole = size.map(|side| side as f32);
        let mut colour = alpha(style.colour, style.transparency);
        // A button with a picture for it does not darken as well.
        if own.is_none() {
            for channel in &mut colour[..3] {
                *channel *= dim;
            }
        }
        // The part of the image shown, in its pixels.
        let mut part = [0.0, 0.0, whole[0], whole[1]];
        if style.rect_size[0] > 0.0 && style.rect_size[1] > 0.0 {
            let [x, y] = style.rect_offset;
            part = [x, y, x + style.rect_size[0], y + style.rect_size[1]];
        }
        let sides = [part[2] - part[0], part[3] - part[1]];
        let room = [edges[2] - edges[0], edges[3] - edges[1]];
        if room[0] <= 0.0 || room[1] <= 0.0 {
            return;
        }
        let round = corners(look);
        let mut show = |edges: [f32; 4], part: [f32; 4], tile: [f32; 2], round: [f32; 4]| {
            let paint = GuiPaint::Image {
                name: name.clone(),
                uv: [
                    part[0] / whole[0],
                    part[1] / whole[1],
                    part[2] / whole[0],
                    part[3] / whole[1],
                ],
                tile,
                pixelated: style.pixelated,
            };
            let mut quad = lie.quad(edges, colour, paint);
            quad.corners = round;
            self.push(quad);
        };
        match style.scale_type {
            1 => {
                for (edges, part) in slices(style, edges, part, look.place.scale) {
                    show(edges, part, [1.0; 2], [0.0; 4]);
                }
            }
            2 => {
                let tile = [
                    style.tile.x.length(room[0], look.place.scale),
                    style.tile.y.length(room[1], look.place.scale),
                ];
                if tile[0] >= 1.0 && tile[1] >= 1.0 {
                    let times = [room[0] / tile[0], room[1] / tile[1]];
                    show(edges, part, times, round);
                }
            }
            3 => {
                let by = (room[0] / sides[0]).min(room[1] / sides[1]);
                let half = [sides[0] * by / 2.0, sides[1] * by / 2.0];
                let middle = [(edges[0] + edges[2]) / 2.0, (edges[1] + edges[3]) / 2.0];
                let fitted = [
                    middle[0] - half[0],
                    middle[1] - half[1],
                    middle[0] + half[0],
                    middle[1] + half[1],
                ];
                show(fitted, part, [1.0; 2], round);
            }
            4 => {
                let by = (room[0] / sides[0]).max(room[1] / sides[1]);
                let cut = [0, 1].map(|axis| (sides[axis] - room[axis] / by) / 2.0);
                let part = [
                    part[0] + cut[0],
                    part[1] + cut[1],
                    part[2] - cut[0],
                    part[3] - cut[1],
                ];
                show(edges, part, [1.0; 2], round);
            }
            _ => show(edges, part, [1.0; 2], round),
        }
    }

    /// The picture of a `ViewportFrame`'s world.
    fn view(&mut self, look: &Look, colour: [f32; 4], lie: &Lie, edges: [f32; 4]) {
        let mut quad = lie.quad(edges, colour, GuiPaint::View(name_of(look.id)));
        quad.corners = corners(look);
        if self.push(quad) {
            let side = |from: f32, to: f32| (to - from).round().max(1.0) as u32;
            self.views.push(Shown {
                id: look.id,
                size: [side(edges[0], edges[2]), side(edges[1], edges[3])],
            });
        }
    }

    fn words(&mut self, look: &Look, lie: &Lie, edges: [f32; 4]) {
        let (Some(words), Some(style)) = (look.words, look.object.text.as_deref()) else {
            return;
        };
        let mut lie = Lie {
            clip: own_clip(look),
            ..*lie
        };
        if look.object.kind == Kind::Box && lie.rotation % 360.0 == 0.0 {
            lie.clip = narrowed(lie.clip, edges);
        }
        let [x, y, ..] = look.words_box;
        let at = if lie.rotation % 360.0 == 0.0 {
            [x.round(), y.round()]
        } else {
            [x, y]
        };
        let plain = Lie {
            gradient: None,
            ..lie
        };
        if let Some(caret) = &look.caret {
            for [l, t, r, b] in &caret.selected {
                let edges = [at[0] + l, at[1] + t, at[0] + r, at[1] + b];
                self.push(plain.quad(edges, SELECTED, GuiPaint::Solid));
            }
        }
        let colour = match &style.typing {
            Some(typing) if look.placeholder => typing.placeholder_colour,
            _ => style.colour,
        };
        let ink = |own: Option<Colour>, transparency: Option<f32>| {
            alpha(
                own.unwrap_or(colour),
                transparency.unwrap_or(style.transparency),
            )
        };
        let by = self.by;
        let mark = |rect: &placewright_text::Rect| {
            let [x, y] = [at[0] + rect.x * by, at[1] + rect.y * by];
            lie.quad(
                [x, y, x + rect.width * by, y + rect.height * by],
                ink(rect.colour, rect.transparency),
                GuiPaint::Solid,
            )
        };
        for rect in words.rects.iter().filter(|r| r.kind == RectKind::Mark) {
            self.push(mark(rect));
        }
        // What is round the letters is all drawn before any of them.
        for stroke in look.parts.strokes.iter().filter(|stroke| !stroke.border) {
            let gradient = self.gradient(stroke.gradient.as_deref(), look);
            let lie = Lie { gradient, ..lie };
            let mut colour = alpha(stroke.colour, stroke.transparency);
            let width = thickness(look, stroke);
            // Wide outlines of letters side by side lie over each other, so a faded one
            // is drawn whole and faded as one picture.
            let faded = (colour[3] < 1.0 && width > THIN).then_some(colour[3]);
            if faded.is_some() {
                colour[3] = 1.0;
                self.levels.push(Vec::new());
            }
            for glyph in &words.glyphs {
                self.glyph(
                    &lie,
                    glyph.key.stroked(width),
                    at,
                    [glyph.x, glyph.y],
                    colour,
                );
            }
            if let Some(faded) = faded {
                let quads = self.levels.pop().unwrap_or_default();
                self.fade(quads, faded, lie.clip);
            }
        }
        let mut stroke = alpha(style.stroke, style.stroke_transparency);
        stroke[3] *= 1.0 - style.transparency.clamp(0.0, 1.0);
        for glyph in &words.glyphs {
            let place = [glyph.x, glyph.y];
            if let Some(own) = &glyph.stroke {
                let width = own.width * look.place.scale;
                let colour = alpha(own.colour, own.transparency);
                self.glyph(&plain, glyph.key.stroked(width), at, place, colour);
            } else if shown(stroke) {
                let width = TEXT_STROKE * look.place.scale;
                self.glyph(&plain, glyph.key.stroked(width), at, place, stroke);
            }
        }
        let over = |r: &&placewright_text::Rect| r.kind == RectKind::Strikethrough;
        for rect in words.rects.iter().filter(|r| r.kind == RectKind::Underline) {
            self.push(mark(rect));
        }
        for glyph in &words.glyphs {
            let colour = ink(glyph.colour, glyph.transparency);
            self.glyph(&lie, glyph.key, at, [glyph.x, glyph.y], colour);
        }
        for rect in words.rects.iter().filter(over) {
            self.push(mark(rect));
        }
        if let Some([l, t, r, b]) = look.caret.as_ref().and_then(|caret| caret.bar) {
            let edges = [at[0] + l, at[1] + t, at[0] + r, at[1] + b].map(f32::round);
            self.push(plain.quad(edges, alpha(style.colour, 0.0), GuiPaint::Solid));
        }
    }

    fn glyph(&mut self, lie: &Lie, key: GlyphKey, at: [f32; 2], pen: [f32; 2], colour: [f32; 4]) {
        if !shown(colour) {
            return;
        }
        let (key, pen) = if self.by == 1.0 {
            (key, pen)
        } else {
            let (key, x) = key.scaled(self.by, pen[0]);
            (key, [x, (pen[1] * self.by).round()])
        };
        let slot = self.atlas.slot(self.fonts, key);
        let [width, height] = slot.size.map(|side| side as f32);
        let [x, y] = [at[0] + pen[0] + slot.left, at[1] + pen[1] + slot.top];
        let edges = [x, y, x + width, y + height];
        // One that is wholly outside needs no quad: a long list scrolls through a small
        // window.
        let [left, top, right, bottom] = lie.clip;
        let outside = edges[2] <= left || edges[0] >= right || edges[3] <= top || y >= bottom;
        if outside && lie.rotation == 0.0 {
            return;
        }
        let [u, v] = slot.at.map(|n| n as f32);
        let uv = [u, v, u + width, v + height];
        self.push(lie.quad(edges, colour, GuiPaint::Glyph { uv }));
    }

    /// The thumbs of a scrolling frame's bars.
    fn bars(&mut self, look: &Look, bars: [Option<placewright_gui::Bar>; 2]) {
        let Some(style) = look.object.scroll.as_deref() else {
            return;
        };
        let lie = Lie {
            centre: look.place.centre(),
            rotation: look.place.rotation,
            clip: look.place.clip,
            gradient: None,
        };
        let colour = alpha(style.bar_colour, style.bar_transparency);
        for bar in bars.into_iter().flatten() {
            let edges = bar.thumb.map(|n| (n * self.by).round());
            let mut quad = lie.quad(edges, colour, GuiPaint::Solid);
            quad.corners = [quad.half[0].min(quad.half[1]); 4];
            self.push(quad);
        }
    }
}

/// How much of its colour an object keeps: a button that colours itself darkens under
/// the pointer.
fn dimmed(look: &Look) -> f32 {
    match look.state {
        State::Hover if look.object.colours_itself => HOVERED,
        State::Press if look.object.colours_itself => PRESSED,
        _ => 1.0,
    }
}

fn thickness(look: &Look, stroke: &Stroke) -> f32 {
    if stroke.scaled {
        stroke.thickness * shorter(look.place.size)
    } else {
        stroke.thickness * look.place.scale
    }
}

/// The nine pieces of an image whose `ScaleType` is `Slice`: where each goes and the
/// part of the image it shows. The corners keep their size, or shrink alike when there
/// is no room for them.
fn slices(
    style: &ImageStyle,
    edges: [f32; 4],
    part: [f32; 4],
    scale: f32,
) -> Vec<([f32; 4], [f32; 4])> {
    let sides = [part[2] - part[0], part[3] - part[1]];
    let room = [edges[2] - edges[0], edges[3] - edges[1]];
    let [left, top, right, bottom] = style.slice;
    let first = [left.clamp(0.0, sides[0]), top.clamp(0.0, sides[1])];
    let last = [
        right.clamp(first[0], sides[0]),
        bottom.clamp(first[1], sides[1]),
    ];
    let by = [0, 1].iter().fold(style.slice_scale * scale, |by, &axis| {
        let kept = first[axis] + sides[axis] - last[axis];
        if kept * by > room[axis] {
            room[axis] / kept
        } else {
            by
        }
    });
    let cuts = [0, 1].map(|axis| {
        let near = (first[axis] * by).round().min(room[axis]);
        let far = ((sides[axis] - last[axis]) * by).round();
        [
            (edges[axis], part[axis]),
            (edges[axis] + near, part[axis] + first[axis]),
            (
                (edges[axis + 2] - far).max(edges[axis] + near),
                part[axis] + last[axis],
            ),
            (edges[axis + 2], part[axis + 2]),
        ]
    });
    let mut pieces = Vec::with_capacity(9);
    for down in cuts[1].windows(2) {
        for across in cuts[0].windows(2) {
            let piece = |of: fn((f32, f32)) -> f32| {
                [of(across[0]), of(down[0]), of(across[1]), of(down[1])]
            };
            let (to, from) = (piece(|cut| cut.0), piece(|cut| cut.1));
            if to[2] > to[0] && to[3] > to[1] {
                pieces.push((to, from));
            }
        }
    }
    pieces
}
