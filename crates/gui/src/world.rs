//! Where the layers are: over the picture, on the face of a part, or facing the camera
//! at a part.

use placewright_core::constraint::seat;
use placewright_core::value::vector::{add, cross, dot, length, scale, sub};
use placewright_core::value::{CFrame, UDim2};
use placewright_core::{DataModel, InstanceId, Value};

use crate::solve::lengths;
use crate::tree::{Layer, LayerKind, Where};
use crate::INSET;

/// What the player sees through: the window, and the camera if there is one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The window's size in the interface's pixels.
    pub size: [f32; 2],
    pub camera: Option<Camera>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub cframe: CFrame,
    /// Up and down, in degrees.
    pub field_of_view: f32,
    /// Half of how many studs up and down it takes in, if it is orthographic.
    pub parallel: Option<f32>,
    /// How many times as much it takes in across and up for being stretched.
    pub takes_in: [f32; 2],
}

impl View {
    /// How many studs a pixel is across and down, `depth` studs in front of the camera.
    fn studs_per_pixel(&self, camera: &Camera, depth: f32) -> [f32; 2] {
        let half = match camera.parallel {
            Some(half) => half,
            None => depth * (camera.field_of_view.clamp(1.0, 179.0).to_radians() / 2.0).tan(),
        };
        camera
            .takes_in
            .map(|n| 2.0 * half * n / self.size[1].max(1.0))
    }

    /// The way the player looks through a pixel of the window: from the camera, as far
    /// as the plane one stud in front of it.
    pub fn ray(&self, pixel: [f32; 2]) -> Option<([f32; 3], [f32; 3])> {
        let camera = self.camera?;
        let unit = self.studs_per_pixel(&camera, 1.0);
        let across = (pixel[0] - self.size[0] / 2.0) * unit[0];
        let up = -(pixel[1] - self.size[1] / 2.0) * unit[1];
        let at = camera.cframe;
        Some(match camera.parallel {
            Some(_) => (at.point_to_world([across, up, 0.0]), at.look_vector()),
            None => (at.position, at.vector_to_world([across, up, -1.0])),
        })
    }
}

impl View {
    /// The pixel of the window that a point in front of the camera is seen at.
    pub(crate) fn pixel(&self, point: [f32; 3]) -> Option<[f32; 2]> {
        let camera = self.camera?;
        let to = camera.cframe.point_to_object(point);
        let depth = -to[2];
        if depth <= 0.0 {
            return None;
        }
        let step = self.studs_per_pixel(&camera, depth);
        Some([
            self.size[0] / 2.0 + to[0] / step[0],
            self.size[1] / 2.0 - to[1] / step[1],
        ])
    }
}

/// Where a ray meets a layer in the world: the pixel of the layer, and how many times
/// the ray's direction away it is.
pub(crate) fn meet(
    place: &Where,
    (from, direction): ([f32; 3], [f32; 3]),
) -> Option<([f32; 2], f32)> {
    let Where::World {
        origin,
        right,
        down,
        ..
    } = place
    else {
        return None;
    };
    let normal = cross(*right, *down);
    let facing = dot(direction, normal);
    if facing == 0.0 {
        return None;
    }
    let away = dot(sub(*origin, from), normal) / facing;
    if away <= 0.0 {
        return None;
    }
    let on = sub(add(from, scale(direction, away)), *origin);
    let along = |axis: [f32; 3]| dot(on, axis) / dot(axis, axis).max(f32::MIN_POSITIVE);
    Some(([along(*right), along(*down)], away))
}

/// The frame and the size of what a layer is attached to: a part, an attachment in one,
/// or a model, which stands where its first part does.
fn adornee(model: &DataModel, id: InstanceId) -> Option<(CFrame, [f32; 3])> {
    let is = |id, class: &str| model.is_a(id, class).unwrap_or(false);
    let cframe = |id| model.read(id).cframe("CFrame");
    if is(id, "BasePart") {
        let size = model.read(id).vector("Size").unwrap_or_default();
        return Some((cframe(id)?, size));
    }
    if is(id, "Attachment") {
        let (part, local) = seat(model, id)?;
        let at = match part {
            Some(part) => cframe(part)?.times(&local),
            None => local,
        };
        return Some((at, [0.0; 3]));
    }
    if is(id, "Model") {
        let first = match model.read(id).instance("PrimaryPart") {
            Some(part) => Some(part),
            None => model
                .descendants(id)
                .ok()?
                .into_iter()
                .find(|part| is(*part, "BasePart")),
        };
        return adornee(model, first.filter(|part| is(*part, "BasePart"))?);
    }
    None
}

/// The outward direction, the right and the down of a part's face as its viewer sees
/// them, in the part's own axes. By `NormalId`.
fn face(number: u32) -> ([f32; 3], [f32; 3], [f32; 3]) {
    match number {
        0 => ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, -1.0, 0.0]),
        1 => ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        2 => ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
        3 => ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]),
        4 => ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        _ => ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
    }
}

/// How far in front of its face a `SurfaceGui` is drawn, in studs, so that the two do
/// not flicker through each other.
const LIFT: f32 = 0.01;

/// The size of a layer in pixels, where it is and how far away.
type Located = ([f32; 2], Where, f32);

pub(crate) fn locate(
    model: &DataModel,
    id: InstanceId,
    layer: &Layer,
    view: &View,
    display: f32,
    local_player: Option<InstanceId>,
) -> Located {
    let found = match &layer.kind {
        // One that is off is laid out all the same, for scripts to read.
        LayerKind::Screen { insets, .. } => {
            let (size, place, _) = screen(*insets, view);
            let place = if layer.enabled { place } else { Where::Nowhere };
            return (size, place, 0.0);
        }
        _ if !layer.enabled => None,
        LayerKind::Surface { .. } => surface(model, id, layer, view),
        LayerKind::Billboard { .. } => billboard(model, id, layer, view, display, local_player),
    };
    found.unwrap_or((layer.size, Where::Nowhere, 0.0))
}

/// Where the player's character is while it holds a tool.
pub(crate) fn held_tool(model: &DataModel, player: Option<InstanceId>) -> Option<[f32; 3]> {
    let character = model.read(player?).instance("Character")?;
    model.find_first_child_of_class(character, "Tool").ok()??;
    let root = model
        .find_first_child(character, "HumanoidRootPart")
        .ok()??;
    Some(model.read(root).cframe("CFrame")?.position)
}

/// Whether a click on a layer is the held tool's: it is on a part, further from the
/// character than its `ToolPunchThroughDistance`.
pub(crate) fn is_past_reach(
    kind: &LayerKind,
    place: &Where,
    size: [f32; 2],
    hand: Option<[f32; 3]>,
) -> bool {
    let (
        LayerKind::Surface { punch, .. },
        Where::World {
            origin,
            right,
            down,
            ..
        },
        Some(hand),
    ) = (kind, place, hand)
    else {
        return false;
    };
    // To the nearest point of its rectangle.
    let from = sub(hand, *origin);
    let on = |axis: [f32; 3], most: f32| {
        let along = dot(from, axis) / dot(axis, axis).max(f32::MIN_POSITIVE);
        scale(axis, along.clamp(0.0, most))
    };
    let nearest = add(on(*right, size[0]), on(*down, size[1]));
    length(sub(from, nearest)) > *punch
}

/// What a `BillboardGui`'s `CurrentDistance` is, and whether its change is told: it is
/// where it goes in steps.
pub(crate) fn told_distance(
    model: &DataModel,
    id: InstanceId,
    layer: &Layer,
    view: &View,
) -> Option<(f32, bool)> {
    let LayerKind::Billboard { step, .. } = &layer.kind else {
        return None;
    };
    let on = layer.adornee.or_else(|| model.parent(id).ok().flatten())?;
    let (at, _) = adornee(model, on)?;
    let away = length(sub(view.camera?.cframe.position, at.position));
    if *step > 0.0 {
        return Some(((away / step).floor() * step, true));
    }
    Some((away, false))
}

pub(crate) fn tell_distance(model: &mut DataModel, id: InstanceId, away: Option<(f32, bool)>) {
    let Some((away, told)) = away else {
        return;
    };
    let value = Value::Number(f64::from(away));
    let _ = if told {
        model.set_unchecked(id, "CurrentDistance", value)
    } else {
        model.set_unchecked_quietly(id, "CurrentDistance", value)
    };
}

fn screen(insets: u32, view: &View) -> Located {
    let [width, height] = view.size;
    // Every one counts its pixels from below the top bar.
    let place = Where::Screen {
        offset: [0.0, INSET],
    };
    match insets {
        // Clear of the top bar, or only beside its buttons.
        2 => ([width, (height - INSET).max(0.0)], place, 0.0),
        3 => ([width, INSET.min(height)], place, 0.0),
        _ => (view.size, place, 0.0),
    }
}

fn surface(model: &DataModel, id: InstanceId, layer: &Layer, view: &View) -> Option<Located> {
    let LayerKind::Surface {
        face: number,
        canvas,
        pixels_per_stud,
        z_offset,
        ..
    } = &layer.kind
    else {
        return None;
    };
    let on = layer
        .adornee
        .or_else(|| model.parent(id).ok().flatten())
        .filter(|on| model.is_a(*on, "BasePart").unwrap_or(false))?;
    let (at, size) = adornee(model, on)?;
    let (out, right, down) = face(*number);
    let along = |axis: [f32; 3]| dot(axis.map(f32::abs), size);
    let studs = [along(right), along(down)];
    let pixels = match pixels_per_stud {
        Some(each) => studs.map(|n| n * each),
        None => *canvas,
    };
    if pixels[0] <= 0.0 || pixels[1] <= 0.0 {
        return None;
    }
    let middle = scale(out, along(out) / 2.0 + LIFT + z_offset.max(0.0) * LIFT);
    let across = scale(right, -studs[0] / 2.0);
    let up = scale(down, -studs[1] / 2.0);
    let origin = at.point_to_world(add(middle, add(across, up)));
    let mut distance = 0.0;
    if let Some(camera) = view.camera {
        let to = sub(camera.cframe.position, at.point_to_world(middle));
        distance = length(to);
        let to = match camera.parallel {
            Some(_) => camera.cframe.back_vector(),
            None => to,
        };
        // Seen from behind, a face does not show.
        if dot(to, at.vector_to_world(out)) <= 0.0 {
            return None;
        }
    }
    if layer.max_distance > 0.0 && distance > layer.max_distance {
        return None;
    }
    let place = Where::World {
        origin,
        right: at.vector_to_world(scale(right, studs[0] / pixels[0])),
        down: at.vector_to_world(scale(down, studs[1] / pixels[1])),
        on_top: layer.on_top,
    };
    Some((pixels, place, distance))
}

fn billboard(
    model: &DataModel,
    id: InstanceId,
    layer: &Layer,
    view: &View,
    display: f32,
    local_player: Option<InstanceId>,
) -> Option<Located> {
    let LayerKind::Billboard {
        size,
        size_offset,
        studs,
        studs_world,
        extents,
        extents_world,
        nearest,
        farthest,
        hidden_from,
        ..
    } = &layer.kind
    else {
        return None;
    };
    if hidden_from.is_some() && *hidden_from == local_player {
        return None;
    }
    let camera = view.camera?;
    let on = layer.adornee.or_else(|| model.parent(id).ok().flatten())?;
    let (at, bounds) = adornee(model, on)?;
    let half = scale(bounds, 0.5);
    let axes = [
        camera.cframe.right_vector(),
        camera.cframe.up_vector(),
        camera.cframe.back_vector(),
    ];
    let own = [0, 1, 2].map(|k| extents_world[k] * half[k]);
    let mut centre = add(at.position, at.vector_to_world(add(*studs_world, own)));
    for (axis, (stud, extent)) in axes.iter().zip(studs.iter().zip(extents)) {
        // How far the part reaches the way the camera sees it.
        let reach = dot(at.vector_to_object(*axis).map(f32::abs), half);
        centre = add(centre, scale(*axis, stud + extent * reach));
    }
    let to = camera.cframe.point_to_object(centre);
    let depth = -to[2];
    let distance = length(to);
    if depth <= 0.1 || (layer.max_distance > 0.0 && distance > layer.max_distance) {
        return None;
    }
    // The distance its size in studs is worked out for may be held in bounds.
    let mut seen_from = depth.max(*nearest);
    if *farthest > 0.0 {
        seen_from = seen_from.min(*farthest);
    }
    let pixels = billboard_pixels(
        *size,
        view.studs_per_pixel(&camera, seen_from).map(|n| 1.0 / n),
    );
    if pixels[0] < 1.0 || pixels[1] < 1.0 {
        return None;
    }
    let step = view.studs_per_pixel(&camera, depth);
    // On whole pixels of the window, so that its words are sharp.
    let middle = [
        view.size[0] / 2.0 + to[0] / step[0],
        view.size[1] / 2.0 - to[1] / step[1],
    ];
    let corner = [
        middle[0] + (size_offset[0] - 0.5) * pixels[0],
        middle[1] - (size_offset[1] + 0.5) * pixels[1],
    ]
    .map(|n| (n * display).round() / display);
    if layer.on_top {
        return Some((pixels, Where::Screen { offset: corner }, distance));
    }
    let from_middle = [
        (corner[0] - view.size[0] / 2.0) * step[0],
        -(corner[1] - view.size[1] / 2.0) * step[1],
        -depth,
    ];
    let place = Where::World {
        origin: camera.cframe.point_to_world(from_middle),
        right: scale(axes[0], step[0]),
        down: scale(axes[1], -step[1]),
        on_top: false,
    };
    Some((pixels, place, distance))
}

/// A `BillboardGui`'s size in pixels: its scale is in studs.
fn billboard_pixels(size: UDim2, pixels_per_stud: [f32; 2]) -> [f32; 2] {
    lengths(size, pixels_per_stud, 1.0).map(|n| n.max(0.0).round())
}
