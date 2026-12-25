//! Where a video is heard from: the part its `SurfaceGui` is on, or everywhere.

use placewright_core::value::vector::{dot, length, scale, sub};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId};
use placewright_sound::mix::Place;
use placewright_sound::{rolled_off, spread};

/// How fast sound goes, in metres a second.
const SPEED_OF_SOUND: f32 = 340.0;
/// How far the Doppler effect moves a pitch at the most.
const PITCH: [f64; 2] = [0.25, 4.0];

type Vector = [f32; 3];

fn is(model: &DataModel, id: InstanceId, class: &str) -> bool {
    model.is_a(id, class) == Ok(true)
}

/// Where the part is whose surface the interface `layer` is on.
fn part_of(model: &DataModel, layer: InstanceId) -> Option<Vector> {
    if !is(model, layer, "SurfaceGuiBase") {
        return None;
    }
    let adornee = model.read(layer).instance("Adornee");
    let on = adornee.or_else(|| model.parent(layer).ok()?)?;
    let workspace = model.service("Workspace")?;
    let inside = is(model, on, "BasePart") && model.is_descendant_of(on, workspace) == Ok(true);
    let frame = model.read(on).cframe("CFrame").filter(|_| inside)?;
    Some(frame.position)
}

fn camera(model: &DataModel) -> Option<CFrame> {
    let camera = model.read(model.service("Workspace")?);
    model
        .read(camera.instance("CurrentCamera")?)
        .cframe("CFrame")
}

/// Where the player hears from, by the properties of `SoundService`; none where it is to
/// be an object and there is none.
fn listener(model: &DataModel) -> Option<CFrame> {
    let own = camera(model).unwrap_or(CFrame::IDENTITY);
    let Some(service) = model.service("SoundService") else {
        return Some(own);
    };
    let read = model.read(service);
    let object = || {
        let object = read.instance("ListenerObject")?;
        model.read(object).cframe("CFrame")
    };
    match read.item("ListenerType", 0) {
        1 => read.cframe("ListenerCFrame"),
        2 => Some(CFrame {
            position: object()?.position,
            ..own
        }),
        3 => object(),
        _ => Some(own),
    }
}

/// The listener of one frame, and how it moves.
pub(super) struct Ear {
    frame: Option<CFrame>,
    velocity: Vector,
    /// How fast sound goes, in studs a second.
    of_sound: f32,
    /// How much of the Doppler effect there is.
    doppler: f32,
    /// How much faster than its distances say a sound fades.
    steeper: f32,
    passed: f32,
}

impl Ear {
    /// `was` is where the listener was a frame ago, and is set to where it is.
    pub(super) fn of(model: &DataModel, was: &mut Option<Vector>, passed: f64) -> Ear {
        let read = model.service("SoundService").map(|id| model.read(id));
        let number = |name: &str, otherwise: f32| {
            let number = read.as_ref().map(|read| read.number(name, otherwise));
            number.unwrap_or(otherwise).max(0.0)
        };
        let frame = listener(model);
        let mut ear = Ear {
            frame,
            velocity: [0.0; 3],
            of_sound: SPEED_OF_SOUND * number("DistanceFactor", 3.33),
            doppler: number("DopplerScale", 1.0),
            steeper: number("RolloffScale", 1.0),
            passed: passed as f32,
        };
        let now = frame.map(|frame| frame.position);
        if let (Some(now), Some(was)) = (now, *was) {
            ear.velocity = ear.velocity(now, was);
        }
        *was = now;
        ear
    }

    /// What is faster than sound was put somewhere else.
    fn velocity(&self, now: Vector, was: Vector) -> Vector {
        if self.passed <= 0.0 {
            return [0.0; 3];
        }
        let velocity = scale(sub(now, was), 1.0 / self.passed);
        if length(velocity) < self.of_sound {
            velocity
        } else {
            [0.0; 3]
        }
    }

    /// How a video on the interface `layer` is heard, and what its pitch is times. `was`
    /// is where its part was a frame ago, and is set to where it is.
    pub(super) fn hears(
        &self,
        model: &DataModel,
        video: InstanceId,
        layer: InstanceId,
        was: &mut Option<Vector>,
    ) -> (Option<Place>, f64) {
        let Some(from) = part_of(model, layer) else {
            *was = None;
            return (None, 1.0);
        };
        let own = was.replace(from);
        let own = own.map_or([0.0; 3], |was| self.velocity(from, was));
        let Some(ear) = &self.frame else {
            let nowhere = Place {
                gain: 0.0,
                direction: [0.0; 3],
                spread: 180.0,
                muffled: None,
            };
            return (Some(nowhere), 1.0);
        };
        let read = model.read(video);
        let within = [
            ("RollOffMinDistance", 1.0),
            ("RollOffMaxDistance", 10_000.0),
        ]
        .map(|(name, otherwise)| read.number(name, otherwise).max(0.0));
        let away = sub(from, ear.position);
        let distance = length(away);
        let place = Place {
            gain: rolled_off(read.item("RollOffMode", 0), distance, within, self.steeper),
            direction: ear.vector_to_object(away),
            spread: spread(distance),
            muffled: None,
        };
        let mut pitch = 1.0;
        if distance > 0.1 && self.of_sound > 0.0 {
            // The way from the part to the listener.
            let way = scale(away, -1.0 / distance);
            let past = |velocity| self.of_sound - self.doppler * dot(velocity, way);
            pitch = f64::from(past(self.velocity) / past(own).max(self.of_sound * 0.05));
        }
        (Some(place), pitch.clamp(PITCH[0], PITCH[1]))
    }
}
