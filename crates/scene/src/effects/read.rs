//! Effects' properties, read from the tree into settings.

use std::rc::Rc;

use placewright_core::value::{ColorSequenceKeypoint, NumberSequenceKeypoint};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::{Color, LightShape, LocalLight, Transform};

use super::curve::{Colors, Curve};
use super::emitter::{Flipbook, InOut, Orientation, Play, Settings, Shape, Source};
use super::ribbon::{BeamSettings, Look, Tiling, TrailSettings};
use super::{images, math};

/// One instance's properties, each read as the kind of value it is.
#[derive(Clone, Copy)]
pub struct Reader<'a> {
    pub model: &'a DataModel,
    pub id: InstanceId,
}

impl Reader<'_> {
    fn get(&self, name: &str) -> Value {
        self.model.get(self.id, name).unwrap_or(Value::Nil)
    }

    pub fn number(&self, name: &str, otherwise: f32) -> f32 {
        let number = match self.get(name) {
            Value::Number(n) => n as f32,
            Value::Int(n) => n as f32,
            _ => otherwise,
        };
        if number.is_finite() {
            number
        } else {
            otherwise
        }
    }

    pub fn flag(&self, name: &str, otherwise: bool) -> bool {
        match self.get(name) {
            Value::Bool(flag) => flag,
            _ => otherwise,
        }
    }

    fn item(&self, name: &str, otherwise: u32) -> u32 {
        match self.get(name) {
            Value::Enum(item) => item.value,
            _ => otherwise,
        }
    }

    fn range(&self, name: &str, otherwise: [f32; 2]) -> [f32; 2] {
        match self.get(name) {
            Value::NumberRange(range) => [range.min, range.max],
            _ => otherwise,
        }
    }

    fn pair(&self, name: &str) -> [f32; 2] {
        match self.get(name) {
            Value::Vector2(pair) => pair,
            _ => [0.0; 2],
        }
    }

    pub fn vector(&self, name: &str) -> [f32; 3] {
        match self.get(name) {
            Value::Vector3(vector) => vector,
            _ => [0.0; 3],
        }
    }

    pub fn color(&self, name: &str, otherwise: [f32; 3]) -> [f32; 3] {
        match self.get(name) {
            Value::Color3(color) => color,
            _ => otherwise,
        }
    }

    fn curve(&self, name: &str, otherwise: f32) -> Curve {
        match self.get(name) {
            Value::NumberSequence(keys) => {
                let keys: &[NumberSequenceKeypoint] = &keys;
                Curve::new(keys)
            }
            _ => Curve::flat(otherwise),
        }
    }

    fn colors(&self, name: &str) -> Colors {
        match self.get(name) {
            Value::ColorSequence(keys) => {
                let keys: &[ColorSequenceKeypoint] = &keys;
                Colors::new(keys)
            }
            _ => Colors::flat([1.0; 3]),
        }
    }

    fn image(&self, name: &str) -> Option<Rc<str>> {
        match self.get(name) {
            Value::Content(Some(image)) if !image.is_empty() => Some(image),
            _ => None,
        }
    }

    /// The instance a property names, if it is in the tree.
    pub fn instance(&self, name: &str) -> Option<InstanceId> {
        match self.get(name) {
            Value::Instance(id) => id,
            _ => None,
        }
    }

    fn hidden(&self) -> f32 {
        self.number("LocalTransparencyModifier", 0.0)
            .clamp(0.0, 1.0)
    }

    fn brightness(&self) -> f32 {
        self.number("Brightness", 1.0).max(0.0)
    }
}

/// `ParticleEmitter`'s settings.
pub fn emitter(of: Reader<'_>) -> Settings {
    let (across, down) = match of.item("FlipbookLayout", 0) {
        1 => (2, 2),
        2 => (4, 4),
        3 => (8, 8),
        4 => {
            let cells = |name| of.number(name, 1.0).clamp(1.0, 64.0) as u32;
            (cells("FlipbookSizeX"), cells("FlipbookSizeY"))
        }
        _ => (1, 1),
    };
    Settings {
        image: of.image("TextureContent"),
        enabled: of.flag("Enabled", true),
        rate: of.number("Rate", 20.0),
        lifetime: of.range("Lifetime", [5.0, 10.0]),
        speed: of.range("Speed", [5.0, 5.0]),
        spread: of.pair("SpreadAngle"),
        acceleration: of.vector("Acceleration"),
        drag: of.number("Drag", 0.0),
        // The wind moves only what drag holds to the air.
        wind: of.flag("WindAffectsDrag", false) && of.number("Drag", 0.0) > 0.0,
        inheritance: of.number("VelocityInheritance", 0.0),
        locked: of.flag("LockedToPart", false),
        time_scale: of.number("TimeScale", 1.0),
        rotation: of.range("Rotation", [0.0; 2]),
        spin: of.range("RotSpeed", [0.0; 2]),
        size: of.curve("Size", 1.0),
        scale: 1.0,
        transparency: of.curve("Transparency", 0.0),
        squash: of.curve("Squash", 0.0),
        erosion: of.curve("AlphaErosion", 0.0),
        color: of.colors("Color"),
        emission: of.number("LightEmission", 0.0),
        influence: of.number("LightInfluence", 0.0),
        brightness: of.brightness(),
        nearer: of.number("ZOffset", 0.0),
        hidden: of.hidden(),
        orientation: match of.item("Orientation", 0) {
            1 => Orientation::FacingCameraWorldUp,
            2 => Orientation::VelocityParallel,
            3 => Orientation::VelocityPerpendicular,
            _ => Orientation::FacingCamera,
        },
        face: of.item("EmissionDirection", 1),
        shape: match of.item("Shape", 0) {
            1 => Shape::Sphere,
            2 => Shape::Cylinder,
            3 => Shape::Disc,
            _ => Shape::Box,
        },
        surface: of.item("ShapeStyle", 0) == 1,
        in_out: match of.item("ShapeInOut", 0) {
            1 => InOut::Inward,
            2 => InOut::InAndOut,
            _ => InOut::Outward,
        },
        partial: of.number("ShapePartial", 1.0),
        flipbook: (across * down > 1).then(|| Flipbook {
            across,
            down,
            play: match of.item("FlipbookMode", 0) {
                1 => Play::OneShot,
                2 => Play::PingPong,
                3 => Play::Random,
                _ => Play::Loop,
            },
            rate: of.range("FlipbookFramerate", [1.0, 1.0]),
            start_random: of.flag("FlipbookStartRandom", false),
            blend: of.flag("FlipbookBlendFrames", true),
        }),
    }
}

fn look(of: Reader<'_>) -> Look {
    Look {
        image: of.image("TextureContent"),
        enabled: of.flag("Enabled", true),
        color: of.colors("Color"),
        transparency: of.curve("Transparency", 0.5),
        hidden: of.hidden(),
        brightness: of.brightness(),
        emission: of.number("LightEmission", 0.0),
        influence: of.number("LightInfluence", 0.0),
        nearer: of.number("ZOffset", 0.0),
        faces_camera: of.flag("FaceCamera", false),
        tiling: match of.item("TextureMode", 0) {
            1 => Tiling::Wrap,
            2 => Tiling::Static,
            _ => Tiling::Stretch,
        },
        texture_length: of.number("TextureLength", 1.0),
    }
}

pub fn beam(of: Reader<'_>) -> BeamSettings {
    BeamSettings {
        look: look(of),
        segments: of.number("Segments", 10.0) as i64,
        widths: [of.number("Width0", 1.0), of.number("Width1", 1.0)],
        curves: [of.number("CurveSize0", 0.0), of.number("CurveSize1", 0.0)],
        speed: of.number("TextureSpeed", 1.0),
    }
}

pub fn trail(of: Reader<'_>) -> TrailSettings {
    TrailSettings {
        look: look(of),
        lifetime: of.number("Lifetime", 2.0),
        least: of.number("MinLength", 0.1),
        most: of.number("MaxLength", 0.0),
        width: of.curve("WidthScale", 1.0),
    }
}

/// The two emitters of a `Fire`: large, soft flames, and small ones that live longer
/// and rise further.
pub fn fire(of: Reader<'_>) -> [Settings; 2] {
    let size = of.number("Size", 5.0).clamp(2.0, 30.0);
    let heat = of.number("Heat", 9.0).clamp(-25.0, 25.0);
    let outer = of.color("Color", [0.925, 0.545, 0.275]);
    let inner = of.color("SecondaryColor", [0.545, 0.314, 0.216]);
    let shared = Settings {
        image: Some(images::FIRE.into()),
        enabled: of.flag("Enabled", true),
        time_scale: of.number("TimeScale", 1.0),
        hidden: of.hidden(),
        spin: [-60.0, 60.0],
        rotation: [-25.0, 25.0],
        ..Settings::default()
    };
    [
        Settings {
            rate: 34.0,
            lifetime: [0.45, 0.85],
            speed: [heat * 0.45, heat * 0.75],
            spread: [12.0, 12.0],
            size: Curve::through(&[(0.0, 0.45), (0.25, 0.8), (1.0, 0.12)]).times(size),
            transparency: Curve::through(&[(0.0, 1.0), (0.12, 0.35), (0.6, 0.55), (1.0, 1.0)]),
            color: Colors::flat(outer),
            emission: 0.75,
            brightness: 1.3,
            ..shared.clone()
        },
        Settings {
            rate: 22.0,
            lifetime: [0.9, 1.6],
            speed: [heat * 0.4, heat * 0.7],
            spread: [9.0, 9.0],
            acceleration: [0.0, heat * 0.25, 0.0],
            size: Curve::through(&[(0.0, 0.3), (0.3, 0.42), (1.0, 0.04)]).times(size),
            transparency: Curve::through(&[(0.0, 1.0), (0.1, 0.2), (0.7, 0.45), (1.0, 1.0)]),
            color: Colors::flat(inner),
            emission: 1.0,
            brightness: 1.6,
            ..shared
        },
    ]
}

pub fn smoke(of: Reader<'_>) -> Settings {
    let rise = of.number("RiseVelocity", 1.0).clamp(-25.0, 25.0);
    let opacity = of.number("Opacity", 0.5).clamp(0.0, 1.0);
    // The image itself lets light through, so all of it still does.
    let shown = |share: f32| 1.0 - opacity * share;
    Settings {
        image: Some(images::SMOKE.into()),
        enabled: of.flag("Enabled", true),
        time_scale: of.number("TimeScale", 1.0),
        hidden: of.hidden(),
        rate: 9.0,
        lifetime: [4.0, 6.5],
        speed: [rise * 0.85, rise * 1.15],
        spread: [14.0, 14.0],
        rotation: [0.0, 360.0],
        spin: [-18.0, 18.0],
        // Its particles are more than twice as wide as `Size` says.
        size: Curve::through(&[(0.0, 1.0), (1.0, 2.8)]),
        scale: of.number("Size", 1.0).clamp(0.1, 100.0),
        transparency: Curve::through(&[
            (0.0, 1.0),
            (0.12, shown(0.85)),
            (0.5, shown(0.6)),
            (1.0, 1.0),
        ]),
        color: Colors::flat(of.color("Color", [1.0; 3])),
        influence: 1.0,
        ..Settings::default()
    }
}

pub fn sparkles(of: Reader<'_>) -> Settings {
    let color = of.color("SparkleColor", [0.565, 0.098, 1.0]);
    let key = |time: f32, tint: [f32; 3]| ColorSequenceKeypoint {
        time,
        color: [0, 1, 2].map(|c| color[c] * tint[c]),
    };
    Settings {
        image: Some(images::SPARKLE.into()),
        enabled: of.flag("Enabled", true),
        time_scale: of.number("TimeScale", 1.0),
        hidden: of.hidden(),
        rate: 26.0,
        lifetime: [0.7, 1.7],
        speed: [2.0, 5.5],
        spread: [180.0, 180.0],
        acceleration: [0.0, -1.5, 0.0],
        rotation: [0.0, 360.0],
        spin: [-140.0, 140.0],
        size: Curve::through(&[(0.0, 0.2), (0.2, 0.75), (1.0, 0.1)]),
        transparency: Curve::through(&[(0.0, 0.3), (0.2, 0.0), (0.8, 0.1), (1.0, 1.0)]),
        // From a faint green to a faint red.
        color: Colors::new(&[
            key(0.0, [0.86, 1.0, 0.86]),
            key(0.5, [1.0, 1.0, 1.0]),
            key(1.0, [1.0, 0.84, 0.84]),
        ]),
        emission: 0.8,
        brightness: 1.5,
        ..Settings::default()
    }
}

/// How many particles each part of an explosion's look has, all given off at once.
/// They look the same whatever its `BlastRadius`.
pub fn explosion(of: Reader<'_>) -> [(Settings, usize); 4] {
    let shared = Settings {
        enabled: false,
        time_scale: of.number("TimeScale", 1.0),
        hidden: if of.flag("Visible", true) {
            of.hidden()
        } else {
            1.0
        },
        spread: [180.0, 180.0],
        rotation: [0.0, 360.0],
        ..Settings::default()
    };
    let flash = Settings {
        image: Some(images::GLOW.into()),
        lifetime: [0.22, 0.22],
        speed: [0.0, 0.0],
        size: Curve::through(&[(0.0, 6.0), (0.3, 15.0), (1.0, 18.0)]),
        transparency: Curve::through(&[(0.0, 0.0), (0.4, 0.2), (1.0, 1.0)]),
        color: Colors::flat([1.0, 0.9, 0.65]),
        emission: 1.0,
        brightness: 2.0,
        ..shared.clone()
    };
    let key = |time: f32, color: [f32; 3]| ColorSequenceKeypoint { time, color };
    let ball = Settings {
        image: Some(images::BLAST.into()),
        lifetime: [0.45, 0.95],
        speed: [5.0, 16.0],
        drag: 4.0,
        spin: [-90.0, 90.0],
        size: Curve::through(&[(0.0, 2.0), (0.25, 5.0), (1.0, 6.5)]),
        transparency: Curve::through(&[(0.0, 0.0), (0.45, 0.15), (1.0, 1.0)]),
        color: Colors::new(&[
            key(0.0, [1.0, 0.95, 0.7]),
            key(0.3, [1.0, 0.62, 0.2]),
            key(0.7, [0.75, 0.22, 0.06]),
            key(1.0, [0.2, 0.08, 0.05]),
        ]),
        emission: 0.7,
        brightness: 1.7,
        ..shared.clone()
    };
    let smoke = Settings {
        image: Some(images::SMOKE.into()),
        lifetime: [1.0, 2.2],
        speed: [3.0, 9.0],
        drag: 2.5,
        acceleration: [0.0, 3.0, 0.0],
        spin: [-30.0, 30.0],
        size: Curve::through(&[(0.0, 2.5), (1.0, 8.5)]),
        transparency: Curve::through(&[(0.0, 1.0), (0.2, 0.4), (1.0, 1.0)]),
        color: Colors::flat([0.26, 0.24, 0.23]),
        influence: 0.6,
        ..shared.clone()
    };
    let sparks = Settings {
        image: Some(images::SPARKLE.into()),
        lifetime: [0.5, 1.2],
        speed: [16.0, 38.0],
        drag: 1.2,
        acceleration: [0.0, -30.0, 0.0],
        size: Curve::through(&[(0.0, 0.7), (1.0, 0.1)]),
        color: Colors::flat([1.0, 0.7, 0.3]),
        emission: 1.0,
        brightness: 2.0,
        ..shared
    };
    [(smoke, 16), (ball, 26), (sparks, 34), (flash, 1)]
}

/// A light's settings, but for where it is.
#[derive(Clone, Copy, Debug)]
pub struct Light {
    pub enabled: bool,
    pub kind: LightKind,
    color: Color,
    brightness: f32,
    range: f32,
    shadows: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LightKind {
    Point,
    Spot { face: u32, angle: f32 },
    Surface { face: u32, angle: f32 },
}

pub fn light(of: Reader<'_>, class: &str) -> Light {
    let (face, angle) = (of.item("Face", 5), of.number("Angle", 90.0));
    let [r, g, b] = of.color("Color", [1.0; 3]);
    Light {
        enabled: of.flag("Enabled", true),
        kind: match class {
            "SpotLight" => LightKind::Spot { face, angle },
            "SurfaceLight" => LightKind::Surface { face, angle },
            _ => LightKind::Point,
        },
        color: Color::new(r, g, b),
        brightness: of.brightness(),
        range: of.number("Range", 8.0).clamp(0.0, 60.0),
        shadows: of.flag("Shadows", false),
    }
}

/// The turn that brings -Z to a face's own way out, by its number in `NormalId`, as
/// the three rows of a rotation, and which axes of the part its width and height are.
fn facing(face: u32) -> ([[f32; 3]; 3], [usize; 2]) {
    // The columns: across the face, up it, and into the part.
    let (across, up, back, axes): ([f32; 3], [f32; 3], [f32; 3], _) = match face {
        0 => ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [2, 1]),
        1 => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0], [0, 2]),
        2 => ([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0], [0, 1]),
        3 => ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [2, 1]),
        4 => ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [0, 2]),
        _ => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0, 1]),
    };
    ([0, 1, 2].map(|row| [across[row], up[row], back[row]]), axes)
}

impl Light {
    /// The light as it shines from `source`.
    pub fn placed(&self, source: &Source) -> LocalLight {
        let at = |face: u32, out: bool| {
            let (turn, axes) = facing(face);
            let columns = [0, 1, 2].map(|column| {
                source.transform.direction_to_world([
                    turn[0][column],
                    turn[1][column],
                    turn[2][column],
                ])
            });
            let mut transform = Transform {
                position: source.transform.position,
                rotation: [0, 1, 2].map(|row| [columns[0][row], columns[1][row], columns[2][row]]),
            };
            if out {
                let deep = source.size[3 - axes[0] - axes[1]] / 2.0;
                transform.position = math::along(transform.position, transform.look(), deep);
            }
            (transform, axes.map(|axis| source.size[axis]))
        };
        let (transform, shape) = match self.kind {
            LightKind::Point => (source.transform, LightShape::Point),
            LightKind::Spot { face, angle } => (at(face, false).0, LightShape::Spot { angle }),
            LightKind::Surface { face, angle } => {
                let (transform, size) = at(face, true);
                (transform, LightShape::Surface { angle, size })
            }
        };
        LocalLight {
            transform,
            shape,
            color: self.color,
            brightness: self.brightness,
            range: self.range,
            shadows: self.shadows,
        }
    }
}
