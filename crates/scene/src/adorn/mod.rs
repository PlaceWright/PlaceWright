//! Reads the adornments: what a game draws into the world to point something out, such
//! as the box round what is selected and the handles that move it.
//!
//! One shows while it is somewhere under `Workspace`, a `PlayerGui` or the `CoreGui`, its
//! `Visible` is on and its `Adornee` is a part or a model in `Workspace`.

mod letters;
pub(crate) mod movers;
mod shapes;

use std::rc::Rc;

use placewright_classdata::other_variant;
use placewright_core::adorn::{is_live, Grip, Handle, HandleDepth, WireShape, Wires, WIREFRAME};
use placewright_core::value::vector::{length, scale, sub};
use placewright_core::value::CFrame;
use placewright_core::workspace::current_camera;
use placewright_core::{model, DataModel, InstanceId, Reader, Value};
use placewright_render::{Adorn, AdornCorner, AdornDepth, Camera, Color, Renderer};
use placewright_text::Fonts;
use rbx_types::{Axes, Faces, Variant};

use crate::color;
pub(crate) use letters::is_letter;
use letters::Letters;
use shapes::{face, Solid};

/// The classes that show, and what reads each.
const CLASSES: [(&str, Read); 13] = [
    ("SelectionBox", selection_box),
    ("SelectionSphere", selection_sphere),
    ("SurfaceSelection", surface_selection),
    ("Handles", handles),
    ("ArcHandles", arc_handles),
    ("BoxHandleAdornment", handle),
    ("SphereHandleAdornment", handle),
    ("CylinderHandleAdornment", handle),
    ("ConeHandleAdornment", handle),
    ("PyramidHandleAdornment", handle),
    ("LineHandleAdornment", handle),
    ("ImageHandleAdornment", handle),
    (WIREFRAME, handle),
];

type Read = fn(&mut Reading<'_>, Reader<'_>, &str, &On);

/// How far outside a part what lies on its faces is drawn, in studs, so it shows.
const OFF_FACE: f32 = 0.02;

/// How wide the ring of a `SelectionSphere` is, in studs.
const RING: f32 = 0.15;

/// How large the balls of `Handles` are, as a share of half the picture's height, so
/// that they are as easy to press from far as from near.
const HANDLE: f32 = 0.03;

/// How far from a face its handle is, in widths of the handle.
const HANDLE_GAP: f32 = 2.5;

/// An adornment that takes less of half the picture's height than this is left out,
/// unless its `AdornCullingMode` says never to.
const TOO_SMALL: f32 = 0.001;

/// Items of the `AdornShading` enum.
const SHADED: u32 = 1;
const XRAY: u32 = 2;
const XRAY_SHADED: u32 = 3;
const ALWAYS_ON_TOP: u32 = 4;

/// What an adornment is on.
struct On {
    at: CFrame,
    size: [f32; 3],
}

/// Reads the adornments of each frame, and keeps the letters of their labels.
#[derive(Default)]
pub struct Adornments {
    letters: Letters,
    handles: Vec<Handle>,
}

struct Reading<'a> {
    wires: &'a Wires,
    camera: &'a Camera,
    /// Half of the picture's height in studs, one stud from the eye or everywhere.
    half: f32,
    /// The picture's height, in pixels.
    height: f32,
    letters: &'a mut Letters,
    fonts: &'a mut Fonts,
    list: Vec<Adorn>,
    /// The adornment being read, if the pointer can take hold of it, and by what.
    live: Option<(InstanceId, Grip)>,
    handles: Vec<Handle>,
}

impl Adornments {
    /// Every adornment that shows, with what scripts have drawn into the wireframes and
    /// the fonts their labels are written in.
    pub fn read(
        &mut self,
        model: &DataModel,
        wires: &Wires,
        fonts: &mut Fonts,
        camera: &Camera,
    ) -> Vec<Adorn> {
        let height = current_camera(model)
            .and_then(|camera| model.read(camera).pair("ViewportSize"))
            .map_or(1.0, |size| size[1].max(1.0));
        let mut reading = Reading {
            wires,
            camera,
            half: camera.half_size(1.0)[1],
            height,
            letters: &mut self.letters,
            fonts,
            list: Vec::new(),
            live: None,
            handles: Vec::new(),
        };
        for (class, read) in CLASSES {
            for id in model.instances_of(class) {
                let of = model.read(id);
                if of.flag("Visible", true) && is_shown(model, id) {
                    if let Some(on) = adornee(model, of) {
                        reading.live = is_live(model, id).then_some((id, Grip::Whole));
                        read(&mut reading, of, class, &on);
                    }
                }
            }
        }
        reading.live = None;
        for class in ["SelectionPartLasso", "SelectionPointLasso"] {
            for id in model.instances_of(class) {
                let of = model.read(id);
                if of.flag("Visible", true) && is_shown(model, id) {
                    lasso(&mut reading, model, of);
                }
            }
        }
        self.handles = reading.handles;
        reading.list
    }

    /// What was drawn, when last [read](Self::read), of the adornments the pointer can
    /// take hold of.
    pub fn take_handles(&mut self) -> Vec<Handle> {
        std::mem::take(&mut self.handles)
    }

    /// Gives the renderer the letters it has not been given.
    pub fn deliver(&mut self, renderer: &mut dyn Renderer) {
        self.letters.deliver(renderer);
    }
}

/// Whether an instance is where adornments show, and not in one that is hidden.
fn is_shown(model: &DataModel, id: InstanceId) -> bool {
    let mut at = model.parent(id).ok().flatten();
    while let Some(id) = at {
        if matches!(
            model.class_name(id).as_deref(),
            Ok("Workspace" | "PlayerGui" | "CoreGui")
        ) {
            return true;
        }
        if model.is_a(id, "GuiBase3d") == Ok(true) && !model.read(id).flag("Visible", true) {
            return false;
        }
        at = model.parent(id).ok().flatten();
    }
    false
}

fn adornee(tree: &DataModel, of: Reader<'_>) -> Option<On> {
    let id = of.instance("Adornee")?;
    let workspace = tree.service("Workspace")?;
    if tree.is_descendant_of(id, workspace) != Ok(true) {
        return None;
    }
    if let Some(id) = of.instance_of("Adornee", "BasePart") {
        let part = tree.read(id);
        return Some(On {
            at: part.cframe("CFrame")?,
            size: part.finite_vector("Size")?,
        });
    }
    of.instance_of("Adornee", "Model")?;
    if model::parts(tree, id).is_empty() {
        return None;
    }
    let (at, size) = model::bounding_box(tree, id);
    Some(On { at, size })
}

/// How something is drawn, all of it alike.
#[derive(Clone)]
struct Look {
    color: Color,
    transparency: f32,
    lit: bool,
    depth: AdornDepth,
    image: Option<Rc<str>>,
}

impl Look {
    fn plain(color: Color, transparency: f32) -> Look {
        Look {
            color,
            transparency,
            lit: false,
            depth: AdornDepth::Hidden,
            image: None,
        }
    }
}

fn outline(of: Reader<'_>) -> Look {
    let color = color(of, "Color3", Color::WHITE);
    Look::plain(color, of.number_or_infinite("Transparency", 0.0))
}

fn surface(of: Reader<'_>) -> Look {
    let color = color(of, "SurfaceColor3", Color::WHITE);
    Look::plain(color, of.number_or_infinite("SurfaceTransparency", 1.0))
}

impl Reading<'_> {
    fn add(&mut self, solid: Solid, at: &CFrame, look: Look) {
        // A place that is no number fails this too.
        if solid.0.is_empty() || !seen(look.transparency) {
            return;
        }
        let corners = solid.0.into_iter().map(|(corner, normal, uv)| {
            let (corner, normal) = (at.point_to_world(corner), at.vector_to_world(normal));
            let mut corner = AdornCorner::new(corner, normal, look.color, look.transparency);
            corner.uv = uv;
            corner
        });
        let adorn = Adorn {
            corners: corners.collect(),
            image: look.image,
            lit: look.lit,
            depth: look.depth,
        };
        self.push(adorn, at);
    }

    /// Has it drawn, standing at a place, and found there by the pointer.
    fn push(&mut self, adorn: Adorn, at: &CFrame) {
        if adorn.corners.is_empty() {
            return;
        }
        if let Some((id, grip)) = self.live {
            self.handles.push(Handle {
                id,
                grip,
                at: *at,
                triangles: adorn.triangles().collect(),
                lines: adorn.lines().collect(),
                depth: match adorn.depth {
                    AdornDepth::Hidden => HandleDepth::Hidden,
                    AdornDepth::Through => HandleDepth::Through,
                    AdornDepth::OnTop(order) => HandleDepth::OnTop(order),
                },
            });
        }
        self.list.push(adorn);
    }

    /// Says which handle of the adornment being read comes next.
    fn grip(&mut self, grip: Grip) {
        self.live = self.live.map(|(id, _)| (id, grip));
    }

    fn away(&self, at: [f32; 3]) -> f32 {
        length(sub(at, self.camera.seen_from()))
    }

    /// The studs, at a place, that take this share of half the picture's height.
    fn studs(&self, at: [f32; 3], share: f32) -> f32 {
        match self.camera.parallel {
            Some(_) => self.half * share,
            None => self.away(at) * share * self.half,
        }
    }

    /// The way the camera is turned, at a place.
    fn facing(&self, position: [f32; 3]) -> CFrame {
        CFrame {
            position,
            rotation: self.camera.transform.rotation,
        }
    }

    /// Draws a label whose middle is at a place in the world, the right way up in the
    /// picture and as large however far it is.
    fn label(&mut self, at: [f32; 3], text: &str, size: f32, look: Look) {
        let (letters, whole) = self.letters.lay(self.fonts, text, size);
        let pixel = self.studs(at, 2.0 / self.height);
        let facing = self.facing(at);
        for letter in letters {
            let left = (letter.at[0] - whole[0] / 2.0) * pixel;
            let top = (whole[1] / 2.0 - letter.at[1]) * pixel;
            let [wide, high] = letter.size.map(|side| side * pixel);
            let mut solid = Solid::default();
            solid.quad([
                [left, top - high, 0.0],
                [left + wide, top - high, 0.0],
                [left + wide, top, 0.0],
                [left, top, 0.0],
            ]);
            let look = Look {
                image: Some(letter.image),
                ..look.clone()
            };
            self.add(solid, &facing, look);
        }
    }
}

/// The twelve edges of a box, which meet and do not overlap, so that they may be seen
/// through.
fn edges(size: [f32; 3], thick: f32) -> Solid {
    let mut solid = Solid::default();
    for axis in 0..3 {
        let (across, up) = ((axis + 1) % 3, (axis + 2) % 3);
        for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let mut middle = [0.0; 3];
            middle[across] = a * size[across] / 2.0;
            middle[up] = b * size[up] / 2.0;
            let mut beam = [thick; 3];
            // Those along X have the corners.
            beam[axis] = size[axis] + if axis == 0 { thick } else { -thick };
            if beam[axis] > 0.0 {
                solid.cuboid(middle, beam);
            }
        }
    }
    solid
}

fn selection_box(reading: &mut Reading<'_>, of: Reader<'_>, _: &str, on: &On) {
    let thick = of.number("LineThickness", 0.15);
    if thick > 0.0 {
        reading.add(edges(on.size, thick), &on.at, outline(of));
    }
    let mut faces = Solid::default();
    faces.cuboid([0.0; 3], on.size.map(|side| side + OFF_FACE * 2.0));
    reading.add(faces, &on.at, surface(of));
}

fn selection_sphere(reading: &mut Reading<'_>, of: Reader<'_>, _: &str, on: &On) {
    let radius = on.size.iter().fold(0.0_f32, |a, b| a.max(*b)) / 2.0 + OFF_FACE;
    let mut ball = Solid::default();
    ball.ball([0.0; 3], radius);
    reading.add(ball, &on.at, surface(of));
    // The ring is round what is seen of the ball: a circle nearer than its middle, and
    // so a little wider than the ball where the middle is.
    let away = reading.away(on.at.position);
    let seen = if away > radius * 1.01 {
        radius / (1.0 - (radius / away).powi(2)).sqrt()
    } else {
        return;
    };
    let mut ring = Solid::default();
    ring.tube([0.0, 0.0], seen, seen + RING, 360.0);
    let facing = reading.facing(on.at.position);
    let towards = sub(reading.camera.seen_from(), on.at.position);
    let facing = CFrame::look_along(on.at.position, scale(towards, -1.0), facing.up_vector());
    reading.add(ring, &facing, outline(of));
}

/// The faces by the number of their `NormalId` item: the axis, and which end of it.
const FACES: [(Faces, usize, f32); 6] = [
    (Faces::RIGHT, 0, 1.0),
    (Faces::TOP, 1, 1.0),
    (Faces::BACK, 2, 1.0),
    (Faces::LEFT, 0, -1.0),
    (Faces::BOTTOM, 1, -1.0),
    (Faces::FRONT, 2, -1.0),
];

fn surface_selection(reading: &mut Reading<'_>, of: Reader<'_>, _: &str, on: &On) {
    let target = of.item("TargetSurface", 0) as usize;
    if let Some((_, axis, side)) = FACES.get(target) {
        let size = on.size.map(|side| side + OFF_FACE * 2.0);
        reading.add(face([0.0; 3], size, *axis, *side), &on.at, outline(of));
    }
}

fn kept(of: Reader<'_>, name: &str) -> Option<Variant> {
    match of.value(name)? {
        Value::Other(other) => other_variant(&other).cloned(),
        _ => None,
    }
}

/// A frame whose -Z is along an axis of another, towards one end of it.
fn along(at: &CFrame, middle: [f32; 3], axis: usize, side: f32) -> CFrame {
    let mut way = [0.0; 3];
    way[axis] = side;
    let mut up = [0.0; 3];
    up[(axis + 1) % 3] = 1.0;
    let (way, up) = (at.vector_to_world(way), at.vector_to_world(up));
    CFrame::look_along(at.point_to_world(middle), way, up)
}

fn handles(reading: &mut Reading<'_>, of: Reader<'_>, _: &str, on: &On) {
    let shown = match kept(of, "Faces") {
        Some(Variant::Faces(faces)) => faces,
        _ => Faces::all(),
    };
    let arrows = of.item_name("Style").as_deref() == Some("Movement");
    for (n, (face, axis, side)) in FACES.iter().enumerate() {
        if !shown.contains(*face) {
            continue;
        }
        reading.grip(Grip::Face(n as u32));
        let mut middle = [0.0; 3];
        middle[*axis] = side * on.size[*axis] / 2.0;
        let radius = reading.studs(on.at.point_to_world(middle), HANDLE);
        middle[*axis] += side * radius * HANDLE_GAP;
        let mut solid = Solid::default();
        if arrows {
            solid.tube([0.0, radius * 1.5], 0.0, radius * 0.35, 360.0);
            solid.spike(0.0, radius, radius * 2.5, 32, false);
        } else {
            solid.ball([0.0; 3], radius);
        }
        let look = Look {
            lit: true,
            ..outline(of)
        };
        reading.add(solid, &along(&on.at, middle, *axis, *side), look);
    }
}

fn arc_handles(reading: &mut Reading<'_>, of: Reader<'_>, _: &str, on: &On) {
    let shown = match kept(of, "Axes") {
        Some(Variant::Axes(axes)) => axes,
        _ => Axes::all(),
    };
    let ball = reading.studs(on.at.position, HANDLE);
    let radius = length(on.size) / 2.0 + ball;
    for (n, axis) in [Axes::X, Axes::Y, Axes::Z].into_iter().enumerate() {
        if !shown.contains(axis) {
            continue;
        }
        reading.grip(Grip::Ring(n as u32));
        let mut solid = Solid::default();
        let thin = ball / 6.0;
        solid.tube([-thin, thin], radius - thin, radius + thin, 360.0);
        for way in [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]] {
            solid.ball([way[0] * radius, way[1] * radius, 0.0], ball);
        }
        let look = Look {
            lit: true,
            ..outline(of)
        };
        reading.add(solid, &along(&on.at, [0.0; 3], n, 1.0), look);
    }
}

/// How a `HandleAdornment` is drawn: its `Shading`, if it has one, and while that is the
/// default its `AlwaysOnTop`.
fn handle_look(of: Reader<'_>) -> Look {
    let shading = of.item("Shading", 0);
    let order = of.whole("ZIndex", -1);
    let on_top =
        shading == ALWAYS_ON_TOP || shading == 0 && of.flag("AlwaysOnTop", false) && order != -1;
    let depth = match shading {
        XRAY | XRAY_SHADED => AdornDepth::Through,
        _ if on_top => AdornDepth::OnTop(order.clamp(-1, 10) as i32),
        _ => AdornDepth::Hidden,
    };
    Look {
        lit: matches!(shading, SHADED | XRAY_SHADED),
        depth,
        ..outline(of)
    }
}

fn handle(reading: &mut Reading<'_>, of: Reader<'_>, class: &str, on: &On) {
    let size = |name: &str, otherwise: f32| of.number(name, otherwise).max(0.0);
    let shift = of.finite_vector("SizeRelativeOffset").unwrap_or_default();
    let shift = [0, 1, 2].map(|axis| shift[axis] * on.size[axis] / 2.0);
    let own = of.cframe("CFrame").unwrap_or(CFrame::IDENTITY);
    let moved = CFrame {
        position: shift,
        ..CFrame::IDENTITY
    };
    let at = on.at.times(&moved).times(&own);
    let mut look = handle_look(of);
    let never_small = of.item_name("AdornCullingMode").as_deref() == Some("Never");

    let mut solid = Solid::default();
    match class {
        "BoxHandleAdornment" => {
            let size = of.finite_vector("Size").unwrap_or([1.0; 3]);
            solid.cuboid([0.0; 3], size.map(|side| side.max(0.0)));
        }
        "SphereHandleAdornment" => solid.ball([0.0; 3], size("Radius", 1.0)),
        "CylinderHandleAdornment" => {
            let half = size("Height", 1.0) / 2.0;
            let outer = size("Radius", 1.0);
            let inner = size("InnerRadius", 0.0).min(outer);
            solid.tube([-half, half], inner, outer, of.number("Angle", 360.0));
        }
        "ConeHandleAdornment" => {
            let hollow = of.flag("Hollow", false);
            solid.spike(0.0, size("Radius", 0.5), size("Height", 2.0), 32, hollow);
        }
        "PyramidHandleAdornment" => {
            let sides = of.whole("Sides", 4).clamp(3, 32) as usize;
            // `Size` is how wide the base is, from side to side.
            let radius = size("Size", 1.0) / 2.0 / (std::f32::consts::PI / sides as f32).cos();
            solid.spike(0.0, radius, size("Height", 2.0), sides, false);
        }
        "ImageHandleAdornment" => {
            let [w, h] = of.pair("Size").unwrap_or([1.0; 2]).map(|side| side / 2.0);
            // Seen from its front, -Z, its right is towards -X.
            solid.quad([[w, -h, 0.0], [-w, -h, 0.0], [-w, h, 0.0], [w, h, 0.0]]);
            look.image = of.content("ImageContent");
            if look.image.is_none() {
                return;
            }
        }
        "LineHandleAdornment" => {
            let end = [0.0, 0.0, -of.number("Length", 5.0)];
            let mut line = lines(&look);
            let (from, to) = (at.position, at.point_to_world(end));
            let wide = of.number("Thickness", 1.0);
            line.line(from, to, wide, look.color, look.transparency);
            reading.push(line, &at);
            return;
        }
        _ => {
            wires(reading, of, &at, look);
            return;
        }
    }
    let reach = solid.0.iter().map(|corner| length(corner.0));
    let reach = reach.fold(0.0_f32, f32::max);
    if !never_small && reach < reading.studs(at.position, TOO_SMALL) {
        return;
    }
    if of.flag("DoubleSided", false) {
        solid = solid.with_insides();
    }
    reading.add(solid, &at, look);
}

/// Lines drawn as something looks, none in it yet.
fn lines(look: &Look) -> Adorn {
    Adorn {
        depth: look.depth,
        ..Adorn::default()
    }
}

fn wires(reading: &mut Reading<'_>, of: Reader<'_>, at: &CFrame, look: Look) {
    let sizes = of.finite_vector("Scale").unwrap_or([1.0; 3]);
    let place = |point: [f32; 3]| at.point_to_world([0, 1, 2].map(|n| point[n] * sizes[n]));
    let mut all = lines(&look);
    let all_wires = reading.wires;
    for mark in all_wires.get(&of.id).into_iter().flatten() {
        if !seen(mark.transparency) {
            continue;
        }
        let [r, g, b] = mark.color;
        let color = Color::new(r, g, b);
        match &mark.shape {
            WireShape::Line { from, to } => all.line(
                place(*from),
                place(*to),
                mark.thickness,
                color,
                mark.transparency,
            ),
            WireShape::Text { at, text, size } => {
                let look = Look {
                    depth: look.depth,
                    ..Look::plain(color, mark.transparency)
                };
                reading.label(place(*at), text, *size, look);
            }
        }
    }
    reading.push(all, at);
}

/// How wide a lasso is, in pixels.
const LASSO: f32 = 3.0;

/// A line from a `Humanoid`'s torso to a part or a point. Its `Transparency` does nothing,
/// as the public page says of Roblox's.
fn lasso(reading: &mut Reading<'_>, tree: &DataModel, of: Reader<'_>) {
    let body = of
        .instance_of("Humanoid", "Humanoid")
        .and_then(|humanoid| tree.parent(humanoid).ok()?);
    let torso = body.and_then(|body| {
        let names = ["Torso", "UpperTorso", "HumanoidRootPart"];
        let mut found = names.into_iter().filter_map(|name| {
            let limb = tree.find_first_child(body, name).ok()??;
            tree.read(limb).cframe("CFrame")
        });
        found.next()
    });
    let to = match of.instance_of("Part", "BasePart") {
        Some(part) => tree.read(part).cframe("CFrame").map(|at| at.position),
        None => of.finite_vector("Point"),
    };
    if let (Some(from), Some(to)) = (torso, to) {
        let look = Look::plain(color(of, "Color3", Color::WHITE), 0.0);
        let mut line = lines(&look);
        line.line(from.position, to, LASSO, look.color, 0.0);
        reading.push(line, &from);
    }
}

/// Whether anything of so transparent a thing is to be seen. One that is no number is not.
fn seen(transparency: f32) -> bool {
    transparency < 1.0
}
