//! Laying out: how large each object is and where it goes. Only what changed, what is
//! round it and what is in it are worked out again.

use std::rc::Rc;

use placewright_core::value::UDim2;
use placewright_text::{Fonts, Request, TextLayout};

use crate::arrange::Pages;
use crate::style::{Aspect, Kind, Object, Parts};
use crate::tree::{Canvas, Placed, Tree, Words};

/// What a parent tells an object: where to be, how it is turned and what shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Inputs {
    pub position: [f32; 2],
    pub size: [f32; 2],
    /// The point the parent turns about, and by how much.
    pub pivot: [f32; 2],
    pub rotation: f32,
    pub scale: f32,
    pub clip: [f32; 4],
}

/// Farther than anything of a layer.
pub(crate) const FAR: f32 = 100_000.0;
pub(crate) const UNCLIPPED: [f32; 4] = [-FAR, -FAR, FAR, FAR];

pub(crate) fn lengths(udim: UDim2, whole: [f32; 2], scale: f32) -> [f32; 2] {
    [
        udim.x.length(whole[0], scale),
        udim.y.length(whole[1], scale),
    ]
}

/// `UIPadding`'s left, top, right and bottom in pixels, and what a ready-made look adds
/// to each.
pub(crate) fn padding(parts: &Parts, size: [f32; 2], scale: f32) -> [f32; 4] {
    let own = parts.inset * scale;
    let edges = match parts.padding {
        Some([left, top, right, bottom]) => [
            left.length(size[0], scale),
            top.length(size[1], scale),
            right.length(size[0], scale),
            bottom.length(size[1], scale),
        ],
        None => [0.0; 4],
    };
    edges.map(|edge| edge + own)
}

pub(crate) fn within(size: [f32; 2], padding: [f32; 4]) -> [f32; 2] {
    [
        (size[0] - padding[0] - padding[2]).max(0.0),
        (size[1] - padding[1] - padding[3]).max(0.0),
    ]
}

/// The box two boxes share, each left, top, right and bottom. Its right is not past its
/// left, or its bottom its top, where they share none.
pub fn overlap(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

/// A point turned clockwise about another, y down.
pub fn turn(point: [f32; 2], about: [f32; 2], degrees: f32) -> [f32; 2] {
    if degrees == 0.0 {
        return point;
    }
    let (sin, cos) = degrees.to_radians().sin_cos();
    let [x, y] = [point[0] - about[0], point[1] - about[1]];
    [about[0] + x * cos - y * sin, about[1] + x * sin + y * cos]
}

/// The size an aspect ratio gives.
pub(crate) fn with_aspect(aspect: Option<Aspect>, size: [f32; 2], parent: [f32; 2]) -> [f32; 2] {
    let Some(aspect) = aspect else {
        return size;
    };
    let ratio = aspect.ratio;
    let fit = |most: [f32; 2]| {
        let width = most[0].min(most[1] * ratio);
        [width, width / ratio]
    };
    if !aspect.with_parent {
        return fit(size);
    }
    let wanted = if aspect.by_height {
        [size[1] * ratio, size[1]]
    } else {
        [size[0], size[0] / ratio]
    };
    if wanted[0] > parent[0] || wanted[1] > parent[1] {
        fit([wanted[0].min(parent[0]), wanted[1].min(parent[1])])
    } else {
        wanted
    }
}

/// Lays the layers out.
pub(crate) struct Solver<'a> {
    pub tree: &'a mut Tree,
    pub fonts: &'a mut Fonts,
    pub pages: &'a mut Pages,
    /// The text box being typed in.
    pub focus: Option<usize>,
    /// Its text with what an input method is composing in it, while one is.
    pub composed: Option<Rc<str>>,
    /// Every node placed in this round.
    pub placed: Vec<usize>,
}

impl Solver<'_> {
    /// The words an object shows, laid out for a box of `bounds`. `None` if it is not of
    /// a class that shows text.
    pub fn words(
        &mut self,
        index: usize,
        bounds: [f32; 2],
        scale: f32,
        keep: bool,
    ) -> Option<Rc<TextLayout>> {
        let node = self.tree.get(index);
        let object = self.tree.object(index)?;
        let style = object.text.as_ref()?;
        let typing = self.focus == Some(index);
        let composed = self.composed.clone().filter(|_| typing);
        let placeholder = style.typing.is_some() && style.text.is_empty() && composed.is_none();
        let generation = self.fonts.generation();
        if let Some(words) = &node.words {
            if words.bounds == bounds
                && words.scale == scale
                && words.placeholder == placeholder
                && (words.generation == generation || !words.layout.pending)
            {
                return Some(words.layout.clone());
            }
        }
        let node_text = node.translated.as_ref();
        let text = match &style.typing {
            Some(typing) if placeholder => node_text.unwrap_or(&typing.placeholder),
            Some(_) => composed.as_ref().unwrap_or(&style.text),
            None => node_text.unwrap_or(&style.text),
        };
        let limits = node.parts.text_limits;
        let scaled = style.scaled.then(|| {
            let (least, most) = limits.unwrap_or((1.0, 100.0));
            (least.max(1.0) * scale, most.max(least).max(1.0) * scale)
        });
        let size = match limits {
            Some((least, most)) => style.size.min(most.max(least)).max(least),
            None => style.size,
        };
        let request = Request {
            rich: style.rich && !typing && !placeholder,
            size: (size * scale).max(1.0),
            line_height: style.line_height,
            bounds: Some(bounds),
            wrapped: style.wrapped,
            scaled,
            truncate: if typing {
                Default::default()
            } else {
                style.truncate
            },
            x_align: style.x_align,
            y_align: style.y_align,
            max_graphemes: style.max_graphemes,
            direction: style.direction,
            features: &style.features,
            ..Request::new(text, &style.face, style.size)
        };
        let layout = Rc::new(self.fonts.layout(&request));
        if keep {
            self.tree.get_mut(index).words = Some(Words {
                bounds,
                scale,
                generation,
                placeholder,
                layout: layout.clone(),
            });
        }
        Some(layout)
    }

    /// Whether a node is a `Path2D`, which takes no room.
    pub fn is_path(&self, index: usize) -> bool {
        let object = self.tree.object(index);
        object.is_some_and(|object| object.kind == Kind::Path)
    }

    /// How large an object is in a parent with this much room.
    pub fn measure(&mut self, index: usize, room: [f32; 2], scale: f32) -> [f32; 2] {
        if let Some((for_room, for_scale, size)) = self.tree.get(index).measured {
            if for_room == room && for_scale == scale {
                return size;
            }
        }
        let Some(object) = self.tree.object(index) else {
            return [0.0; 2];
        };
        let parts = &self.tree.get(index).parts;
        let own = parts.scale;
        let inner = scale * own;
        let basis = match object.size_constraint {
            1 => [room[0]; 2],
            2 => [room[1]; 2],
            _ => room,
        };
        let mut size = lengths(object.size, basis, scale).map(|n| (n * own).max(0.0));
        let limits = parts.limits.map(|(least, most)| {
            (
                least.map(|n| n.max(0.0) * inner),
                most.map(|n| n.max(0.0) * inner),
            )
        });
        let automatic = object.automatic;
        if automatic != [false; 2] {
            let most = [0, 1].map(|axis| {
                let limit = limits.map_or(f32::INFINITY, |(_, most)| most[axis]);
                if automatic[axis] {
                    limit
                } else {
                    size[axis].min(limit)
                }
            });
            let need = self.need(index, size, most, automatic, inner);
            for axis in [0, 1] {
                if automatic[axis] {
                    size[axis] = size[axis].max(need[axis]);
                }
            }
        }
        if let Some((least, most)) = limits {
            for axis in [0, 1] {
                size[axis] = size[axis].min(most[axis]).max(least[axis]);
            }
        }
        size = with_aspect(self.tree.get(index).parts.aspect, size, room);
        self.tree.get_mut(index).measured = Some((room, scale, size));
        size
    }

    /// The room what is in an object needs, for `AutomaticSize`.
    fn need(
        &mut self,
        index: usize,
        size: [f32; 2],
        most: [f32; 2],
        open: [bool; 2],
        scale: f32,
    ) -> [f32; 2] {
        let edges = padding(&self.tree.get(index).parts, size, scale);
        let sides = [edges[0] + edges[2], edges[1] + edges[3]];
        let mut need = [0.0_f32; 2];
        let room = [0, 1].map(|axis| (most[axis] - sides[axis]).max(0.0));
        if let Some(words) = self.words(index, room, scale, false) {
            // A line that just fits must still fit once the box is as wide as it.
            need = words.size.map(f32::ceil);
        }
        let inside = within(size, edges);
        let arranged = self.arrange(index, inside, open, scale);
        [0, 1].map(|axis| need[axis].max(arranged.extent[axis]) + sides[axis])
    }

    /// Puts an object, and what is in it, where its parent says.
    pub fn place(&mut self, index: usize, inputs: Inputs) {
        let node = self.tree.get(index);
        if !node.stale && !node.below && node.inputs == Some(inputs) {
            return;
        }
        let Some(object) = self.tree.object(index) else {
            return;
        };
        let size = inputs.size;
        let middle = [
            inputs.position[0] + size[0] / 2.0,
            inputs.position[1] + size[1] / 2.0,
        ];
        let centre = turn(middle, inputs.pivot, inputs.rotation);
        let position = [centre[0] - size[0] / 2.0, centre[1] - size[1] / 2.0];
        let rotation = inputs.rotation + object.rotation;
        let scale = inputs.scale * node.parts.scale;
        let mut inner_clip = inputs.clip;
        // A turned frame clips nothing, as Roblox documents.
        let clips = object.clips && rotation % 360.0 == 0.0;
        let edges = padding(&node.parts, size, scale);
        let mut origin = [position[0] + edges[0], position[1] + edges[1]];
        let mut room = within(size, edges);
        let mut canvas = Canvas::default();
        if object.scroll.is_some() {
            canvas = self.canvas(index, size, scale);
            let left = position[0] + canvas.left;
            if clips {
                let window = [
                    left,
                    position[1],
                    left + canvas.window[0],
                    position[1] + canvas.window[1],
                ];
                inner_clip = overlap(inner_clip, window);
            }
            let whole = [0, 1].map(|axis| canvas.canvas[axis].max(canvas.window[axis]));
            let edges = padding(&self.tree.get(index).parts, canvas.window, scale);
            origin = [
                left + edges[0] - canvas.position[0] - canvas.stretch[0],
                position[1] + edges[1] - canvas.position[1] - canvas.stretch[1],
            ];
            room = within(whole, edges);
        } else if clips {
            let own = [
                position[0],
                position[1],
                position[0] + size[0],
                position[1] + size[1],
            ];
            inner_clip = overlap(inner_clip, own);
        }
        let place = Placed {
            position,
            size,
            rotation,
            scale,
            clip: inputs.clip,
            inner_clip,
        };
        self.words(index, within(size, edges), scale, true);
        let node = self.tree.get_mut(index);
        node.stale = false;
        node.below = false;
        node.inputs = Some(inputs);
        node.place = place;
        node.canvas = canvas;
        self.placed.push(index);
        self.fill(index, origin, room, place);
    }

    /// Places everything in a node, whose room starts at `origin`.
    pub fn fill(&mut self, index: usize, origin: [f32; 2], room: [f32; 2], place: Placed) {
        let arranged = self.arrange(index, room, [false; 2], place.scale);
        let mut rows = Vec::new();
        for (row, cells) in arranged.cells {
            rows.push(row);
            let node = self.tree.get_mut(row);
            if node.cells.as_ref() != Some(&cells) {
                node.cells = Some(cells);
                node.stale = true;
            }
        }
        for (child, offset, size) in arranged.items {
            let row = rows.contains(&child);
            let node = self.tree.get_mut(child);
            if node.cells.is_some() && !row {
                node.cells = None;
                node.stale = true;
            }
            let inputs = Inputs {
                position: [origin[0] + offset[0], origin[1] + offset[1]],
                size,
                pivot: place.centre(),
                rotation: place.rotation,
                scale: place.scale,
                clip: place.inner_clip,
            };
            self.place(child, inputs);
        }
    }

    /// How a scrolling frame's canvas lies in it.
    fn canvas(&mut self, index: usize, size: [f32; 2], scale: f32) -> Canvas {
        let Some(style) = self
            .tree
            .object(index)
            .and_then(|object| object.scroll.as_deref())
            .cloned()
        else {
            return Canvas::default();
        };
        let bar = style.bar * scale;
        let mut window = size;
        let mut canvas = [0.0; 2];
        let mut bars = [false; 2];
        // The bar that takes room may make the other one needed, so twice round.
        for _ in 0..2 {
            canvas = lengths(style.canvas, window, scale);
            if style.automatic != [false; 2] {
                let edges = padding(&self.tree.get(index).parts, window, scale);
                let room = within([0, 1].map(|axis| canvas[axis].max(window[axis])), edges);
                let arranged = self.arrange(index, room, style.automatic, scale);
                for axis in [0, 1] {
                    if style.automatic[axis] {
                        let need = arranged.extent[axis] + edges[axis] + edges[axis + 2];
                        canvas[axis] = canvas[axis].max(need);
                    }
                }
            }
            for axis in [0, 1] {
                let needed = canvas[axis] > window[axis] + 0.01 && style.ways[axis];
                bars[axis] = match style.insets[axis] {
                    1 => needed,
                    2 => true,
                    _ => false,
                };
            }
            // The bar across is along the bottom and takes from the height.
            window = [
                (size[0] - if bars[1] { bar } else { 0.0 }).max(0.0),
                (size[1] - if bars[0] { bar } else { 0.0 }).max(0.0),
            ];
        }
        let mut lies = Canvas {
            window,
            left: if bars[1] && style.bar_left { bar } else { 0.0 },
            canvas,
            position: [0.0; 2],
            stretch: self.tree.get(index).stretch,
        };
        let reach = lies.reach();
        lies.position = [0, 1].map(|axis| style.position[axis].clamp(0.0, reach[axis]));
        lies
    }

    /// The box an object with no layout to place it has in its parent's room.
    pub fn own_box(&mut self, index: usize, room: [f32; 2], scale: f32) -> ([f32; 2], [f32; 2]) {
        let size = self.measure(index, room, scale);
        let Some(Object {
            position, anchor, ..
        }) = self.tree.object(index)
        else {
            return ([0.0; 2], size);
        };
        let at = lengths(*position, room, scale);
        (
            [at[0] - anchor[0] * size[0], at[1] - anchor[1] * size[1]],
            size,
        )
    }
}
