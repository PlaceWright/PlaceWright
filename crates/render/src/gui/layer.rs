//! An interface as a frame holds it: layers of quads, each in a plane of its own.

use std::ops::Range;
use std::rc::Rc;

/// Farther than any pixel of a layer, and still exact to a part of a pixel.
pub(super) const FARTHEST: f32 = 100_000.0;

/// One interface, all of whose shapes lie in one plane, in pixels, y down.
#[derive(Clone, Debug, PartialEq)]
pub struct GuiLayer {
    pub place: GuiPlace,
    /// The same `Rc` as the last frame's says nothing in it has changed.
    pub shapes: Rc<GuiShapes>,
}

/// Where a layer is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GuiPlace {
    /// Over the finished picture, moved right and down by `offset` pixels.
    Screen { offset: [f32; 2] },
    /// In the world, seen from both sides: the pixel (x, y) is at
    /// `origin + x * right + y * down`.
    World {
        origin: [f32; 3],
        right: [f32; 3],
        down: [f32; 3],
        /// Whether it shows through what is in front of it.
        on_top: bool,
        /// Multiplies its colours, in linear light: 1 shows them as they are.
        light: [f32; 3],
    },
}

/// What a layer draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GuiShapes {
    pub quads: Vec<GuiQuad>,
    /// The quads drawn, in order, each over the last; the rest belong to groups.
    pub main: Range<u32>,
    /// Inner groups before those that show them.
    pub groups: Vec<GuiGroup>,
    pub gradients: Vec<GuiGradient>,
}

/// Quads drawn into a texture of their own, which a quad with [`GuiPaint::Group`] then
/// shows as one picture.
#[derive(Clone, Debug, PartialEq)]
pub struct GuiGroup {
    pub quads: Range<u32>,
    /// What of the layer it holds: left, top, right, bottom.
    pub bounds: [f32; 4],
}

/// One rectangle.
#[derive(Clone, Debug, PartialEq)]
pub struct GuiQuad {
    pub centre: [f32; 2],
    /// Half its width and half its height.
    pub half: [f32; 2],
    /// Degrees clockwise about the centre.
    pub rotation: f32,
    /// Left, top, right, bottom: nothing shows outside. It is not turned.
    pub clip: [f32; 4],
    /// sRGB, straight alpha.
    pub colour: [f32; 4],
    pub paint: GuiPaint,
    /// Corner radii in pixels: top left, top right, bottom right, bottom left. Never
    /// drawn as more than half the shorter side.
    pub corners: [f32; 4],
    /// `None` fills the shape. Else only the band between these two distances outside
    /// its edge shows, less than 0 being inside: (0, 3) is an outline 3 pixels wide
    /// round it.
    pub band: Option<(f32, f32, GuiJoin)>,
    /// Which of the shapes' gradients multiplies its colour.
    pub gradient: Option<u32>,
}

impl GuiQuad {
    /// The place that hides nothing, for [`clip`](Self::clip).
    pub const UNCLIPPED: [f32; 4] = [-FARTHEST, -FARTHEST, FARTHEST, FARTHEST];

    /// A plain filled rectangle from its left, top, right and bottom edges.
    pub fn filled(edges: [f32; 4], colour: [f32; 4]) -> GuiQuad {
        let [left, top, right, bottom] = edges;
        GuiQuad {
            centre: [(left + right) / 2.0, (top + bottom) / 2.0],
            half: [(right - left) / 2.0, (bottom - top) / 2.0],
            rotation: 0.0,
            clip: GuiQuad::UNCLIPPED,
            colour,
            paint: GuiPaint::Solid,
            corners: [0.0; 4],
            band: None,
            gradient: None,
        }
    }
}

/// How an outline turns a square corner. A rounded corner's outline is round.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GuiJoin {
    #[default]
    Round,
    Bevel,
    Mitre,
}

/// What fills a rectangle.
#[derive(Clone, Debug, PartialEq)]
pub enum GuiPaint {
    Solid,
    /// How much of each pixel the glyph atlas covers.
    Glyph {
        /// Left, top, right, bottom in the atlas's texels.
        uv: [f32; 4],
    },
    Image {
        /// The name the image was given to the renderer under. One never given is not
        /// drawn.
        name: Rc<str>,
        /// Left, top, right, bottom of the part shown, each from 0 to 1.
        uv: [f32; 4],
        /// How many times that part repeats across and down.
        tile: [f32; 2],
        /// Whether its texels show as squares.
        pixelated: bool,
    },
    /// The whole of a [`Viewport`](crate::Viewport)'s picture, by its name. One that is
    /// not drawn yet shows nothing.
    View(Rc<str>),
    /// What a group drew where the rectangle lies: the rectangle, turned or not, is a
    /// window on the group's `bounds`. In a group, only one that comes before it.
    Group(u32),
    /// The rectangle blurred, or the shade that one blurred casts into it.
    Shadow(GuiShadow),
}

/// A blurred shape. It takes no notice of the rectangle's `band`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuiShadow {
    /// The standard deviation of its blur, in pixels.
    pub blur: f32,
    pub cast: GuiCast,
}

/// Where a [`GuiShadow`] shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GuiCast {
    /// All round.
    Whole,
    /// Only outside this shape.
    Outside(GuiShape),
    /// The rectangle is not blurred but holds the shade: all of it shows but for this
    /// shape, which is.
    Into(GuiShape),
}

/// A rectangle beside another, turned as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuiShape {
    /// How far its middle is from the other's, along the other's own axes.
    pub offset: [f32; 2],
    pub half: [f32; 2],
    pub corners: [f32; 4],
}

/// Colour and alpha that change over the plane, linear between stops.
///
/// At a point of the layer's plane, u is `along.x * x + along.y * y + start`, and v the
/// same of `across`; `shape` says what t is of the two.
#[derive(Clone, Debug, PartialEq)]
pub struct GuiGradient {
    /// t and an sRGB colour, t never falling. None is white.
    pub stops_colour: Vec<(f32, [f32; 3])>,
    /// t and an alpha, t never falling. None is 1.
    pub stops_alpha: Vec<(f32, f32)>,
    pub along: [f32; 2],
    pub start: f32,
    /// How v changes across and down, and what it is at the layer's corner. A line reads
    /// none of it.
    pub across: ([f32; 2], f32),
    pub shape: GuiGradientShape,
    pub tile: GuiGradientTile,
}

/// How a gradient runs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum GuiGradientShape {
    /// Along a line: t is u.
    #[default]
    Line,
    /// Out from a point: t is the length of (u, v).
    Round,
    /// Round a point, clockwise from the way u grows: t is 1 after this share of a whole
    /// turn.
    Sweep(f32),
}

/// What a gradient shows where t is less than 0 or more than 1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GuiGradientTile {
    /// The colour of the nearer end.
    #[default]
    Clamp,
    Repeat,
    /// Repeated, every other time backwards.
    Mirror,
}
