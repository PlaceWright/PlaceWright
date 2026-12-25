//! Quads made ready for the device: the draws that cover them, and their bytes.

use std::ops::Range;
use std::rc::Rc;

use crate::gui::layer::FARTHEST;
use crate::gui::{
    GuiCast, GuiGradient, GuiGradientShape, GuiGradientTile, GuiPaint, GuiQuad, GuiShapes,
};

/// The bytes of one quad on the device.
pub(super) const QUAD_BYTES: usize = 128;

/// Marks a quad with no gradient.
const NO_GRADIENT: u32 = u32::MAX;

/// The texture a run of quads reads beside the glyphs.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Texture {
    /// None of them reads one.
    Any,
    Image(Rc<str>),
    Group(usize),
}

/// Quads one draw covers.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Batch {
    pub(super) texture: Texture,
    pub(super) quads: Range<u32>,
}

/// Where a group's texture lies in its layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Lies {
    /// The layer's pixel at the texture's top left.
    pub(super) origin: [f32; 2],
    /// Texels to a pixel: 1 unless the group is larger than a texture can be.
    pub(super) scale: f32,
    /// The texels it covers.
    pub(super) size: [u32; 2],
}

/// Where the texture of a group with these bounds lies: on the layer's whole pixels, at
/// its own scale unless it is larger than `most`.
pub(super) fn lies(bounds: [f32; 4], most: u32) -> Lies {
    let edge = |value: f32| {
        if value.is_finite() {
            value.clamp(-FARTHEST, FARTHEST)
        } else {
            0.0
        }
    };
    let [left, top] = [edge(bounds[0]).floor(), edge(bounds[1]).floor()];
    let wide = (edge(bounds[2]).ceil() - left).max(1.0);
    let tall = (edge(bounds[3]).ceil() - top).max(1.0);
    let scale = (most as f32 / wide.max(tall)).min(1.0);
    let side = |pixels: f32| ((pixels * scale).ceil() as u32).clamp(1, most);
    Lies {
        origin: [left, top],
        scale,
        size: [side(wide), side(tall)],
    }
}

/// The draws that cover `range` of the shapes' quads in order: as few as the images they
/// read allow. A quad is left out whose image `has` not come, or which shows a group
/// that is not before `groups`.
pub(super) fn batches(
    shapes: &GuiShapes,
    range: Range<u32>,
    groups: usize,
    has: &dyn Fn(&str) -> bool,
) -> Vec<Batch> {
    let end = range.end.min(shapes.quads.len() as u32);
    let mut out: Vec<Batch> = Vec::new();
    // The last name asked about: quads that read one image mostly come together.
    let mut asked: Option<(&Rc<str>, bool)> = None;
    for index in range.start.min(end)..end {
        let texture = match &shapes.quads[index as usize].paint {
            GuiPaint::Solid | GuiPaint::Glyph { .. } | GuiPaint::Shadow(_) => Texture::Any,
            GuiPaint::Image { name, .. } | GuiPaint::View(name) => {
                let known = asked.filter(|(last, _)| *last == name).map(|(_, has)| has);
                let come = known.unwrap_or_else(|| has(name));
                asked = Some((name, come));
                if !come {
                    continue;
                }
                Texture::Image(Rc::clone(name))
            }
            GuiPaint::Group(group) => {
                if *group as usize >= groups {
                    continue;
                }
                Texture::Group(*group as usize)
            }
        };
        if let Some(last) = out.last_mut().filter(|last| last.quads.end == index) {
            if texture == Texture::Any || last.texture == texture {
                last.quads.end += 1;
                continue;
            }
            if last.texture == Texture::Any {
                last.texture = texture;
                last.quads.end += 1;
                continue;
            }
        }
        out.push(Batch {
            texture,
            quads: index..index + 1,
        });
    }
    out
}

/// A quad as the device takes it, in the order `gui.wgsl` declares it. `groups` says
/// what each group covers and where its texture lies, and `linear` whether a viewport's
/// picture is read as linear light.
pub(super) fn encoded(
    quad: &GuiQuad,
    groups: &[([f32; 4], Lies)],
    gradients: usize,
    linear: bool,
) -> [u8; QUAD_BYTES] {
    let mut scale = 0.0;
    let mut spare = 0.0;
    let mut deep = None;
    let (paint, uv, tile) = match &quad.paint {
        GuiPaint::Solid => (0, [0.0; 4], [1.0; 2]),
        GuiPaint::Glyph { uv } => (1, *uv, [1.0; 2]),
        GuiPaint::Image {
            uv,
            tile,
            pixelated,
            ..
        } => (if *pixelated { 3 } else { 2 }, *uv, *tile),
        GuiPaint::View(_) => (if linear { 6 } else { 5 }, [0.0; 4], [1.0; 2]),
        GuiPaint::Group(index) => {
            let held = groups.get(*index as usize);
            let uv = held.map_or([0.0; 4], |(b, lies)| {
                let texel = |value: f32, axis: usize| (value - lies.origin[axis]) * lies.scale;
                [
                    texel(b[0], 0),
                    texel(b[1], 1),
                    texel(b[2], 0),
                    texel(b[3], 1),
                ]
            });
            scale = held.map_or(1.0, |(_, lies)| lies.scale);
            (4, uv, held.map_or([0.0; 2], |(_, lies)| lies.origin))
        }
        GuiPaint::Shadow(shadow) => {
            deep = Some(shadow.blur.max(0.0));
            let (paint, other) = match shadow.cast {
                GuiCast::Whole => (7, None),
                GuiCast::Outside(shape) => (7, Some(shape)),
                GuiCast::Into(shape) => (8, Some(shape)),
            };
            let Some(shape) = other else {
                return encoded_as(quad, (7, [-1.0; 4], [0.0; 2]), [0.0; 2], deep, gradients);
            };
            let [x, y] = shape.offset;
            let half = shape.half.map(|side| side.max(0.0));
            [scale, spare] = [shape.corners[2], shape.corners[3]];
            let corners = [shape.corners[0], shape.corners[1]];
            (paint, [x, y, half[0], half[1]], corners)
        }
    };
    encoded_as(quad, (paint, uv, tile), [scale, spare], deep, gradients)
}

/// A quad's bytes, its paint made numbers: which it is, where it is read and how often,
/// the last two numbers beside the band, and what stands in for the band.
fn encoded_as(
    quad: &GuiQuad,
    (paint, uv, tile): (u32, [f32; 4], [f32; 2]),
    [scale, spare]: [f32; 2],
    deep: Option<f32>,
    gradients: usize,
) -> [u8; QUAD_BYTES] {
    let (sin, cos) = quad.rotation.to_radians().sin_cos();
    let clip = quad.clip.map(|edge| edge.clamp(-FARTHEST, FARTHEST));
    let (low, high, join, banded) = match (deep, quad.band) {
        (Some(deep), _) => (deep, 0.0, 0, 0),
        (None, None) => (0.0, 0.0, 0, 0),
        (None, Some((low, high, join))) => (low, high, join as u32, 1),
    };
    let gradient = quad
        .gradient
        .filter(|index| (*index as usize) < gradients)
        .unwrap_or(NO_GRADIENT);
    let floats = [
        [quad.centre[0], quad.centre[1], quad.half[0], quad.half[1]],
        clip,
        quad.corners,
        quad.colour,
        uv,
        [tile[0], tile[1], cos, sin],
        [low, high, scale, spare],
    ];
    let mut out = [0; QUAD_BYTES];
    let words = floats
        .iter()
        .flatten()
        .map(|value| value.to_le_bytes())
        .chain([paint, join, banded, gradient].map(u32::to_le_bytes));
    for (to, from) in out.chunks_exact_mut(4).zip(words) {
        to.copy_from_slice(&from);
    }
    out
}

/// Gradients as the shader reads them: three entries for each, then all their stops.
pub(super) fn packed(gradients: &[GuiGradient]) -> Vec<[f32; 4]> {
    let mut heads = Vec::with_capacity(gradients.len() * 3);
    let mut stops: Vec<[f32; 4]> = Vec::new();
    let first = gradients.len() * 3;
    for gradient in gradients {
        let tile = match gradient.tile {
            GuiGradientTile::Clamp => 0.0,
            GuiGradientTile::Repeat => 1.0,
            GuiGradientTile::Mirror => 2.0,
        };
        let colour = first + stops.len();
        stops.extend(
            gradient
                .stops_colour
                .iter()
                .map(|(t, c)| [*t, c[0], c[1], c[2]]),
        );
        if gradient.stops_colour.is_empty() {
            stops.push([0.0, 1.0, 1.0, 1.0]);
        }
        let alpha = first + stops.len();
        stops.extend(gradient.stops_alpha.iter().map(|(t, a)| [*t, *a, 0.0, 0.0]));
        if gradient.stops_alpha.is_empty() {
            stops.push([0.0, 1.0, 0.0, 0.0]);
        }
        let end = first + stops.len();
        heads.push([gradient.along[0], gradient.along[1], gradient.start, tile]);
        heads.push([colour, alpha - colour, alpha, end - alpha].map(|n| n as f32));
        let (across, start) = gradient.across;
        let shape = match gradient.shape {
            GuiGradientShape::Line => 0.0,
            GuiGradientShape::Round => -1.0,
            GuiGradientShape::Sweep(turn) => turn.clamp(0.001, 1.0),
        };
        heads.push([across[0], across[1], start, shape]);
    }
    heads.extend(stops);
    heads
}
