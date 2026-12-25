//! What an object's look comes to in pixels and colours: its edges, corners and shadows,
//! its gradients, the pieces of a sliced image, and the ready-made looks.

use placewright_gui::{turn, Colour, Gradient, ImageStyle, Kind, Look, Shadow, State, Stroke};
use placewright_render::{GuiGradient, GuiGradientShape, GuiGradientTile};

/// How much of its colour a button keeps under the pointer, and pressed.
const HOVERED: f32 = 0.8;
const PRESSED: f32 = 0.65;

pub(super) fn alpha(colour: Colour, transparency: f32) -> [f32; 4] {
    let [r, g, b] = colour;
    [r, g, b, 1.0 - transparency.clamp(0.0, 1.0)]
}

pub(super) fn shown(colour: [f32; 4]) -> bool {
    colour[3] > 0.0
}

/// A box on whole pixels, unless it is turned.
pub(super) fn edges_of(look: &Look) -> [f32; 4] {
    let [x, y] = look.place.position;
    let [w, h] = look.place.size;
    let edges = [x, y, x + w, y + h];
    if look.place.rotation % 360.0 == 0.0 {
        edges.map(f32::round)
    } else {
        edges
    }
}

pub(super) fn shorter(size: [f32; 2]) -> f32 {
    size[0].min(size[1])
}

pub(super) fn corners(look: &Look) -> [f32; 4] {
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
pub(super) fn own_clip(look: &Look) -> [f32; 4] {
    if look.object.clips {
        look.place.inner_clip
    } else {
        look.place.clip
    }
}

pub(super) fn narrowed(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

/// A gradient over an object's box, turned with it: along it by its rotation, or round its
/// middle.
pub(super) fn gradient_over(gradient: &Gradient, look: &Look) -> GuiGradient {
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

/// How far a shadow is blurred, as a standard deviation, how far it is moved and how
/// much larger it is on each side, in pixels.
pub(super) fn shade(look: &Look, shadow: &Shadow) -> (f32, [f32; 2], [f32; 2]) {
    let place = look.place;
    let area = |area: placewright_core::value::UDim2| {
        [
            area.x.length(place.size[0], place.scale),
            area.y.length(place.size[1], place.scale),
        ]
    };
    let blur = shadow.blur.length(shorter(place.size), place.scale);
    (
        blur.max(0.0) / 2.0,
        area(shadow.offset),
        area(shadow.spread),
    )
}

/// A ready-made look, drawn as the public reference describes it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Preset {
    pub fill: [f32; 4],
    /// A colour and a width, inside the edge.
    pub border: Option<([f32; 4], f32)>,
    pub round: f32,
    /// How far the shadow under it goes; 0 for none.
    pub shade: f32,
}

impl Preset {
    pub fn of(look: &Look) -> Option<Preset> {
        let object = look.object;
        let grey = |shade: f32, alpha: f32| [shade, shade, shade, alpha];
        let bubble = |r: f32, g: f32, b: f32| Preset {
            fill: [r, g, b, 0.8],
            border: Some(([1.0, 1.0, 1.0, 0.35], 1.0)),
            round: 10.0,
            shade: 0.0,
        };
        let plain = Preset {
            fill: grey(0.12, 0.6),
            border: None,
            round: 0.0,
            shade: 0.0,
        };
        let mut found = match (object.kind, object.preset) {
            (Kind::Frame, 1) => bubble(0.15, 0.35, 0.75),
            (Kind::Frame, 2) => plain,
            (Kind::Frame, 3) => Preset {
                round: 8.0,
                ..plain
            },
            (Kind::Frame, 4) => bubble(0.15, 0.55, 0.25),
            (Kind::Frame, 5) => bubble(0.7, 0.18, 0.15),
            (Kind::Frame, 6) => Preset {
                fill: grey(0.3, 0.6),
                shade: 8.0,
                ..plain
            },
            (Kind::Button, 1) => Preset {
                fill: grey(0.05, 1.0),
                border: Some(([0.8, 0.15, 0.1, 1.0], 2.0)),
                round: 6.0,
                shade: 0.0,
            },
            (Kind::Button, 2) => Preset {
                fill: grey(0.05, 1.0),
                border: Some((grey(0.6, 1.0), 2.0)),
                round: 6.0,
                shade: 0.0,
            },
            (Kind::Button, 3) => Preset {
                fill: grey(0.68, 1.0),
                border: None,
                round: 5.0,
                shade: 4.0,
            },
            (Kind::Button, 4) => Preset {
                fill: [0.05, 0.5, 0.9, 1.0],
                border: None,
                round: 5.0,
                shade: 4.0,
            },
            (Kind::Button, 5) => Preset {
                fill: grey(1.0, 1.0),
                border: Some((grey(0.7, 1.0), 1.0)),
                round: 5.0,
                shade: 4.0,
            },
            _ => return None,
        };
        if object.selected && object.colours_itself {
            // Lit up: dark ones lighter, light ones towards blue.
            let [r, g, b, a] = found.fill;
            found.fill = if r > 0.9 {
                [0.75, 0.88, 1.0, a]
            } else {
                [r, g, b, a].map(|n| (n + 0.2).min(1.0))
            };
        }
        Some(found)
    }
}

/// How much of its colour an object keeps: a button that colours itself darkens under
/// the pointer.
pub(super) fn dimmed(look: &Look) -> f32 {
    match look.state {
        State::Hover if look.object.colours_itself => HOVERED,
        State::Press if look.object.colours_itself => PRESSED,
        _ => 1.0,
    }
}

pub(super) fn thickness(look: &Look, stroke: &Stroke) -> f32 {
    if stroke.scaled {
        stroke.thickness * shorter(look.place.size)
    } else {
        stroke.thickness * look.place.scale
    }
}

/// The nine pieces of an image whose `ScaleType` is `Slice`: where each goes and the
/// part of the image it shows. The corners keep their size, or shrink alike when there
/// is no room for them.
pub(super) fn slices(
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
