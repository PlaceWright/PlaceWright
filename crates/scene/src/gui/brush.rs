//! Paints one layer of the interface: each object turned into quads.

use std::rc::Rc;

use placewright_core::{video, InstanceId};
use placewright_gui::{
    overlap, turn, Colour, Gradient, Gui, ImageStyle, Kind, Look, Shadow, State, Step, Stroke,
    ThumbImage,
};
use placewright_render::{
    GuiCast, GuiGradient, GuiGroup, GuiJoin, GuiPaint, GuiQuad, GuiShadow, GuiShape, GuiShapes,
};
use placewright_text::{Fonts, GlyphKey, RectKind, StrokeJoin};

use super::atlas::Atlas;
use super::look::{
    alpha, corners, dimmed, edges_of, gradient_over, own_clip, shade, shorter, shown, slices,
    thickness, Preset,
};
use crate::names::shared;
use crate::pictures::images::ImageFeed;
use crate::viewports::{name_of, Shown};

/// How wide `TextStrokeColor3` is round the letters.
const TEXT_STROKE: f32 = 1.0;
/// The widest outline whose overlaps between letters do not show.
const THIN: f32 = 1.5;
/// What lies over the letters selected in a text box.
const SELECTED: [f32; 4] = [0.0, 0.47, 1.0, 0.4];

/// How the quads of one object lie: turned together about its middle.
#[derive(Clone, Copy)]
pub(super) struct Lie {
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
pub(super) struct Brush<'a> {
    pub gui: &'a Gui,
    /// How many of the pixels it is painted in one that it was laid out in is.
    pub by: f32,
    pub fonts: &'a mut Fonts,
    pub images: &'a mut ImageFeed,
    pub atlas: &'a mut Atlas,
    /// The quads of the layer, and of each `CanvasGroup` being painted in it.
    pub levels: Vec<Vec<GuiQuad>>,
    /// The quads of the groups that are finished.
    pub done: Vec<GuiQuad>,
    pub groups: Vec<GuiGroup>,
    pub gradients: Vec<GuiGradient>,
    pub views: Vec<Shown>,
    /// The objects whose image has come.
    pub loaded: Vec<InstanceId>,
    pub waits: bool,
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
            for selected in caret.selected.iter_mut().chain(&mut caret.composed) {
                *selected = selected.map(|n| n * by);
            }
        }
        Some(look)
    }

    pub fn step(&mut self, step: Step) {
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

    pub fn finish(mut self) -> GuiShapes {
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
        let seen = overlap(around, clip);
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
        self.shadows(look, &lie, edges, false);
        self.push(quad);
        self.shadows(look, &lie, edges, true);
        for stroke in &look.parts.strokes {
            self.outline(look, stroke, edges, false);
        }
    }

    /// The shadows of an object's box: those behind it, or those that fall `into` it.
    fn shadows(&mut self, look: &Look, lie: &Lie, edges: [f32; 4], into: bool) {
        let own = |shadow: &&Shadow| !shadow.text && shadow.into == into;
        for shadow in look.parts.shadows.iter().filter(own) {
            let (deep, [x, y], spread) = shade(look, shadow);
            let round = |by: f32| {
                let by = [by; 4];
                let own = corners(look);
                [0, 1, 2, 3].map(|n| if own[n] > 0.0 { own[n] + by[n] } else { 0.0 })
            };
            let lie = Lie {
                gradient: self.gradient(shadow.gradient.as_deref(), look),
                ..*lie
            };
            let colour = alpha(shadow.colour, shadow.transparency);
            let mut quad = lie.quad(edges, colour, GuiPaint::Solid);
            let half = quad.half;
            if into {
                quad.corners = corners(look);
                let hole = [half[0] - spread[0], half[1] - spread[1]];
                quad.paint = GuiPaint::Shadow(GuiShadow {
                    blur: deep,
                    cast: GuiCast::Into(GuiShape {
                        offset: [x, y],
                        half: hole,
                        corners: round(-spread[0].min(spread[1])).map(|n| n.max(0.0)),
                    }),
                });
                self.push(quad);
                continue;
            }
            // It goes with the box as it is turned.
            let moved = turn([x, y], [0.0; 2], lie.rotation);
            quad.centre = [quad.centre[0] + moved[0], quad.centre[1] + moved[1]];
            quad.half = [half[0] + spread[0], half[1] + spread[1]];
            quad.corners = round(spread[0].min(spread[1])).map(|n| n.max(0.0));
            let cast = if shadow.behind {
                GuiCast::Whole
            } else {
                GuiCast::Outside(GuiShape {
                    offset: [-x, -y],
                    half,
                    corners: corners(look),
                })
            };
            quad.paint = GuiPaint::Shadow(GuiShadow { blur: deep, cast });
            self.push(quad);
        }
    }

    /// A ready-made look in place of an object's own background and border.
    fn preset(&mut self, look: &Look, lie: &Lie, edges: [f32; 4], preset: Preset, dim: f32) {
        let lie = Lie {
            gradient: None,
            ..*lie
        };
        let scale = look.place.scale;
        let round = [preset.round * scale; 4];
        if preset.shade > 0.0 {
            let mut quad = lie.quad(edges, [0.0, 0.0, 0.0, 0.5], GuiPaint::Solid);
            let shape = GuiShape {
                offset: [0.0, -preset.shade / 2.0 * scale],
                half: quad.half,
                corners: round,
            };
            let down = turn([0.0, -shape.offset[1]], [0.0; 2], lie.rotation);
            quad.centre = [quad.centre[0] + down[0], quad.centre[1] + down[1]];
            quad.corners = round;
            quad.paint = GuiPaint::Shadow(GuiShadow {
                blur: preset.shade / 2.0 * scale,
                cast: GuiCast::Outside(shape),
            });
            self.push(quad);
        }
        let dark = |[r, g, b, a]: [f32; 4]| [r * dim, g * dim, b * dim, a];
        let mut quad = lie.quad(edges, dark(preset.fill), GuiPaint::Solid);
        quad.corners = round;
        self.push(quad.clone());
        if let Some((colour, width)) = preset.border {
            quad.colour = dark(colour);
            quad.band = Some((-width * scale, 0.0, GuiJoin::Mitre));
            self.push(quad);
        }
    }

    /// The line of a `Path2D`.
    fn path(&mut self, look: &Look, lie: &Lie) {
        let Some(style) = look.object.path.as_deref() else {
            return;
        };
        let place = look.place;
        let half = style.thickness * place.scale / 2.0;
        let line = style.spline.line(place.size, place.scale);
        let mut colour = alpha(style.colour, style.transparency);
        if half <= 0.0 || line.len() < 2 || !shown(colour) {
            return;
        }
        // Its pieces lie over each other where they meet, so a faded one is drawn whole
        // and faded as one picture.
        let faded = std::mem::replace(&mut colour[3], 1.0);
        if faded < 1.0 {
            self.levels.push(Vec::new());
        }
        let at = |[x, y]: [f32; 2]| [place.position[0] + x, place.position[1] + y];
        let mut put = |from: [f32; 2], to: [f32; 2], thick: f32, round: f32| {
            let way = [to[0] - from[0], to[1] - from[1]];
            let long = way[0].hypot(way[1]);
            let middle = at([(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0]);
            let mut quad = lie.quad([0.0; 4], colour, GuiPaint::Solid);
            quad.centre = turn(middle, lie.centre, lie.rotation);
            quad.half = [long / 2.0 + round, thick];
            quad.rotation = lie.rotation + way[1].atan2(way[0]).to_degrees();
            quad.corners = [round; 4];
            self.push(quad);
        };
        for pair in line.windows(2) {
            put(pair[0], pair[1], half, 0.0);
        }
        // Round where two meet, and square at the ends.
        let ends = style.spline.closed && line.first() == line.last();
        let first = usize::from(!ends);
        for joint in &line[first..line.len() - 1] {
            put(*joint, *joint, half, half);
        }
        if faded < 1.0 {
            let quads = self.levels.pop().unwrap_or_default();
            self.fade(quads, faded, lie.clip);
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
        if object.kind == Kind::Path {
            self.path(look, &lie);
            return;
        }
        let mut fill = alpha(object.background, object.background_transparency);
        let dim = dimmed(look);
        for channel in &mut fill[..3] {
            *channel *= dim;
        }
        let preset = Preset::of(look);
        let solid = fill[3] >= 1.0 && gradient.is_none() && preset.is_none();
        let words_only = object.text.is_some();
        let outlines =
            |stroke: &&Stroke| object.kind != Kind::Canvas && (stroke.border || !words_only);
        if object.kind != Kind::Canvas {
            self.shadows(look, &lie, edges, false);
        }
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
        if let Some(preset) = preset {
            self.preset(look, &lie, edges, preset, dim);
            fill[3] = 0.0;
        }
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
            if object.kind == Kind::Display {
                self.display(look, image, &lie, edges);
            } else {
                self.picture(look, image, &lie, edges, dim);
            }
        }
        if let Some((colour, transparency)) = object.view {
            self.view(look, alpha(colour, transparency), &lie, edges);
        }
        if object.kind == Kind::Video {
            // Nothing is drawn while there is no picture of it.
            let paint = GuiPaint::Image {
                name: shared(video::name_of(look.id)),
                uv: [0.0, 0.0, 1.0, 1.0],
                tile: [1.0; 2],
                pixelated: false,
            };
            let mut quad = lie.quad(edges, [1.0; 4], paint);
            quad.corners = corners(look);
            self.push(quad);
        }
        if object.kind != Kind::Canvas {
            self.shadows(look, &lie, edges, true);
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
        if own.is_none() {
            self.loaded.push(look.id);
        }
        let mut colour = alpha(style.colour, style.transparency);
        // A button with a picture for it does not darken as well.
        if own.is_none() {
            for channel in &mut colour[..3] {
                *channel *= dim;
            }
        }
        let cut = style.rect_size[0] > 0.0 && style.rect_size[1] > 0.0;
        let name = Rc::clone(name);
        self.fit(look, style, (&name, size), cut, (lie, edges), colour);
    }

    /// The video of the player wired to a `VideoDisplay`. Nothing is drawn while there is
    /// no picture of it, and the layer is painted again once that is another.
    fn display(&mut self, look: &Look, style: &ImageStyle, lie: &Lie, edges: [f32; 4]) {
        self.waits = true;
        let Some((name, size)) = self.images.video_on(look.id) else {
            return;
        };
        let colour = alpha(style.colour, style.transparency);
        // As in Studio, a part with no height is a line drawn out over the whole.
        let cut = style.rect_size != [0.0; 2];
        self.fit(look, style, (&name, size), cut, (lie, edges), colour);
    }

    /// An image as its `ScaleType` has it lie in its box, whole or the part `style` says.
    fn fit(
        &mut self,
        look: &Look,
        style: &ImageStyle,
        (name, size): (&Rc<str>, [u32; 2]),
        cut: bool,
        (lie, edges): (&Lie, [f32; 4]),
        colour: [f32; 4],
    ) {
        let whole = size.map(|side| side as f32);
        // The part of the image shown, in its pixels.
        let mut part = [0.0, 0.0, whole[0], whole[1]];
        if cut {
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
                name: shared(name),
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
            lie.clip = overlap(lie.clip, edges);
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
        for shadow in look.parts.shadows.iter().filter(|shadow| shadow.text) {
            let (deep, moved, _) = shade(look, shadow);
            let gradient = self.gradient(shadow.gradient.as_deref(), look);
            let lie = Lie { gradient, ..lie };
            let at = [at[0] + moved[0], at[1] + moved[1]];
            let mut colour = alpha(shadow.colour, shadow.transparency);
            // The blurs of letters side by side lie over each other.
            let faded = std::mem::replace(&mut colour[3], 1.0);
            self.levels.push(Vec::new());
            for glyph in &words.glyphs {
                let key = glyph.key.blurred(deep);
                self.glyph(&lie, key, at, [glyph.x, glyph.y], colour);
            }
            let quads = self.levels.pop().unwrap_or_default();
            if faded < 1.0 {
                self.fade(quads, faded, lie.clip);
            } else if let Some(level) = self.levels.last_mut() {
                level.extend(quads);
            }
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
                    glyph.key.stroked(width).joined(match stroke.join {
                        1 => StrokeJoin::Bevel,
                        2 => StrokeJoin::Mitre,
                        _ => StrokeJoin::Round,
                    }),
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
                let width = if own.scaled {
                    own.width * shorter(look.place.size)
                } else {
                    own.width * look.place.scale
                };
                let colour = alpha(own.colour, own.transparency);
                let key = glyph.key.stroked(width).joined(own.join);
                self.glyph(&plain, key, at, place, colour);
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
        for [l, t, r, b] in look.caret.iter().flat_map(|caret| &caret.composed) {
            let edges = [at[0] + l, at[1] + t, at[0] + r, at[1] + b].map(f32::round);
            self.push(plain.quad(edges, alpha(style.colour, 0.0), GuiPaint::Solid));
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
        if key.emoji().is_some() {
            self.emoji(lie, &key, [at[0] + pen[0], at[1] + pen[1]], colour[3]);
            return;
        }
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

    /// An emoji with its pen at a place, in its own colours. Nothing is drawn round it or
    /// beneath it.
    fn emoji(&mut self, lie: &Lie, key: &GlyphKey, pen: [f32; 2], alpha: f32) {
        if key.is_round() {
            return;
        }
        let (side, above) = key.emoji_square();
        let Some(name) = self.atlas.emoji(self.fonts, key, side) else {
            return;
        };
        let top = pen[1] - above;
        let paint = GuiPaint::Image {
            name,
            uv: [0.0, 0.0, 1.0, 1.0],
            tile: [1.0; 2],
            pixelated: false,
        };
        let edges = [pen[0], top, pen[0] + side, top + side];
        self.push(lie.quad(edges, [1.0, 1.0, 1.0, alpha], paint));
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
        let plain = style.images.iter().all(|image| *image == ThumbImage::Usual);
        for (axis, bar) in bars.into_iter().enumerate() {
            let Some(bar) = bar else {
                continue;
            };
            let edges = bar.thumb.map(|n| (n * self.by).round());
            if !plain {
                self.thumb(&style.images, axis, edges, &lie, colour);
                continue;
            }
            let mut quad = lie.quad(edges, colour, GuiPaint::Solid);
            quad.corners = [quad.half[0].min(quad.half[1]); 4];
            self.push(quad);
        }
    }
}

impl Brush<'_> {
    /// A thumb drawn with images: its two ends as long as it is thick, and what is
    /// between them stretched. That of the bar across is the other's, turned a quarter
    /// back.
    fn thumb(
        &mut self,
        images: &[ThumbImage; 3],
        axis: usize,
        edges: [f32; 4],
        lie: &Lie,
        colour: [f32; 4],
    ) {
        let thick = edges[(1 - axis) + 2] - edges[1 - axis];
        let long = edges[axis + 2] - edges[axis];
        let end = thick.min(long / 2.0);
        let cuts = [0.0, end, long - end, long].map(|n| edges[axis] + n);
        for (image, cut) in images.iter().zip(cuts.windows(2)) {
            let mut piece = edges;
            piece[axis] = cut[0];
            piece[axis + 2] = cut[1];
            let paint = match image {
                ThumbImage::Empty => continue,
                ThumbImage::Usual => GuiPaint::Solid,
                ThumbImage::Own(name) => {
                    if self.images.size_of(name).is_none() {
                        self.waits = true;
                        continue;
                    }
                    GuiPaint::Image {
                        name: shared(name),
                        uv: [0.0, 0.0, 1.0, 1.0],
                        tile: [1.0; 2],
                        pixelated: false,
                    }
                }
            };
            let mut quad = lie.quad(piece, colour, paint);
            if axis == 0 {
                quad.rotation -= 90.0;
                quad.half.swap(0, 1);
            }
            self.push(quad);
        }
    }
}
