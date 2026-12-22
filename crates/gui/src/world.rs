//! Where the layers are: over the picture, on the face of a part, or facing the camera
//! at a part.

use placewright_core::value::{CFrame, UDim2};
use placewright_core::{DataModel, InstanceId, Value};

use crate::solve::lengths;
use crate::tree::{Layer, LayerKind, Where};
use crate::INSET;

/// What the player sees through: the window, and the camera if there is one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The window's size in pixels.
    pub size: [f32; 2],
    pub camera: Option<Camera>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub cframe: CFrame,
    /// Up and down, in degrees.
    pub field_of_view: f32,
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn minus(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scaled(a: [f32; 3], by: f32) -> [f32; 3] {
    a.map(|n| n * by)
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

impl View {
    /// How many studs a pixel is at one stud from the camera.
    fn studs_per_pixel(&self, camera: &Camera) -> f32 {
        let half = (camera.field_of_view.clamp(1.0, 179.0) / 2.0).to_radians();
        2.0 * half.tan() / self.size[1].max(1.0)
    }

    /// The way the player looks through a pixel of the window: from the camera, as far
    /// as the plane one stud in front of it.
    pub fn ray(&self, pixel: [f32; 2]) -> Option<([f32; 3], [f32; 3])> {
        let camera = self.camera?;
        let unit = self.studs_per_pixel(&camera);
        let at = [
            (pixel[0] - self.size[0] / 2.0) * unit,
            -(pixel[1] - self.size[1] / 2.0) * unit,
            -1.0,
        ];
        Some((camera.cframe.position, camera.cframe.vector_to_world(at)))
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
    let away = dot(minus(*origin, from), normal) / facing;
    if away <= 0.0 {
        return None;
    }
    let on = minus(add(from, scaled(direction, away)), *origin);
    let along = |axis: [f32; 3]| dot(on, axis) / dot(axis, axis).max(f32::MIN_POSITIVE);
    Some(([along(*right), along(*down)], away))
}

fn cframe(model: &DataModel, id: InstanceId) -> Option<CFrame> {
    match model.get(id, "CFrame") {
        Ok(Value::CFrame(cframe)) => Some(cframe),
        _ => None,
    }
}

/// The frame and the size of what a layer is attached to: a part, an attachment in one,
/// or a model, which stands where its first part does.
fn adornee(model: &DataModel, id: InstanceId) -> Option<(CFrame, [f32; 3])> {
    let is = |id, class: &str| model.is_a(id, class).unwrap_or(false);
    let up = |id| model.parent(id).ok().flatten();
    if is(id, "BasePart") {
        let size = match model.get(id, "Size") {
            Ok(Value::Vector3(size)) => size,
            _ => [0.0; 3],
        };
        return Some((cframe(model, id)?, size));
    }
    if is(id, "Attachment") {
        let mut at = cframe(model, id)?;
        let mut holder = up(id)?;
        while is(holder, "Attachment") {
            at = cframe(model, holder)?.times(&at);
            holder = up(holder)?;
        }
        return Some((cframe(model, holder)?.times(&at), [0.0; 3]));
    }
    if is(id, "Model") {
        let first = match model.get(id, "PrimaryPart") {
            Ok(Value::Instance(Some(part))) => Some(part),
            _ => model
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
        LayerKind::Billboard { .. } => billboard(model, id, layer, view, local_player),
    };
    found.unwrap_or((layer.size, Where::Nowhere, 0.0))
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
    let middle = scaled(out, along(out) / 2.0 + LIFT + z_offset.max(0.0) * LIFT);
    let across = scaled(right, -studs[0] / 2.0);
    let up = scaled(down, -studs[1] / 2.0);
    let origin = at.point_to_world(add(middle, add(across, up)));
    let mut distance = 0.0;
    if let Some(camera) = view.camera {
        let to = minus(camera.cframe.position, at.point_to_world(middle));
        distance = dot(to, to).sqrt();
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
        right: at.vector_to_world(scaled(right, studs[0] / pixels[0])),
        down: at.vector_to_world(scaled(down, studs[1] / pixels[1])),
        on_top: layer.on_top,
    };
    Some((pixels, place, distance))
}

fn billboard(
    model: &DataModel,
    id: InstanceId,
    layer: &Layer,
    view: &View,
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
    let half = scaled(bounds, 0.5);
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
        centre = add(centre, scaled(*axis, stud + extent * reach));
    }
    let to = camera.cframe.point_to_object(centre);
    let depth = -to[2];
    let distance = dot(to, to).sqrt();
    if depth <= 0.1 || (layer.max_distance > 0.0 && distance > layer.max_distance) {
        return None;
    }
    let unit = view.studs_per_pixel(&camera);
    // The distance its size in studs is worked out for may be held in bounds.
    let mut seen_from = depth.max(*nearest);
    if *farthest > 0.0 {
        seen_from = seen_from.min(*farthest);
    }
    let pixels = billboard_pixels(*size, 1.0 / (unit * seen_from));
    if pixels[0] < 1.0 || pixels[1] < 1.0 {
        return None;
    }
    // On whole pixels of the window, so that its words are sharp.
    let middle = [
        view.size[0] / 2.0 + to[0] / (depth * unit),
        view.size[1] / 2.0 - to[1] / (depth * unit),
    ];
    let corner = [
        (middle[0] + (size_offset[0] - 0.5) * pixels[0]).round(),
        (middle[1] - (size_offset[1] + 0.5) * pixels[1]).round(),
    ];
    if layer.on_top {
        return Some((pixels, Where::Screen { offset: corner }, distance));
    }
    let step = unit * depth;
    let from_middle = [
        (corner[0] - view.size[0] / 2.0) * step,
        -(corner[1] - view.size[1] / 2.0) * step,
        -depth,
    ];
    let place = Where::World {
        origin: camera.cframe.point_to_world(from_middle),
        right: scaled(axes[0], step),
        down: scaled(axes[1], -step),
        on_top: false,
    };
    Some((pixels, place, distance))
}

/// A `BillboardGui`'s size in pixels: its scale is in studs.
fn billboard_pixels(size: UDim2, pixels_per_stud: f32) -> [f32; 2] {
    lengths(size, [pixels_per_stud; 2], 1.0).map(|n| n.max(0.0).round())
}
