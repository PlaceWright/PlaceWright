//! Where sounds are and how far they carry: the listener, the ways a sound fades with its
//! distance, the curves of emitters and listeners, and the Doppler effect.

use std::collections::BTreeMap;

use placewright_core::part::PartShape;
use placewright_core::value::vector::{dot, length, scale, sub};
use placewright_core::value::CFrame;
use placewright_core::{constraint, model, DataModel, InstanceId, Value};
use placewright_sound::mix::Place;

use super::{is, SOUND};
use crate::runtime::Shared;

/// How fast sound goes, in metres a second.
const SPEED_OF_SOUND: f32 = 340.0;
/// The studs an emitter with no curve is heard whole within.
const NEAR: f32 = 4.0;
/// How far the Doppler effect moves a pitch at the most.
const PITCH: [f64; 2] = [0.25, 4.0];

pub(super) type Vector = [f32; 3];

/// Where an instance that has a place is: a part, an attachment, a camera or a model.
pub(super) fn frame_of(of: &DataModel, id: InstanceId) -> Option<CFrame> {
    if is(of, id, constraint::ATTACHMENT) {
        Some(constraint::world_frame(of, id))
    } else if is(of, id, "BasePart") || is(of, id, "Camera") {
        of.read(id).cframe("CFrame")
    } else if is(of, id, model::CLASS) {
        Some(model::pivot(of, id))
    } else {
        None
    }
}

/// What a `Sound` is heard from, if it is heard from a place: the part or the attachment
/// in the world that it is in.
pub(super) fn source_of(of: &DataModel, sound: InstanceId) -> Option<InstanceId> {
    let parent = of.parent(sound).ok()??;
    let placed = is(of, parent, "BasePart") || is(of, parent, constraint::ATTACHMENT);
    let workspace = of.service("Workspace")?;
    (placed && of.is_descendant_of(parent, workspace) == Ok(true)).then_some(parent)
}

pub(super) fn camera(of: &DataModel) -> Option<InstanceId> {
    of.read(of.service("Workspace")?).instance("CurrentCamera")
}

/// Where every `Sound` is heard from: what `SetListener` was given, or else the properties
/// of `SoundService`. None where it is to be an object and there is none.
pub(super) fn listener(shared: &Shared, of: &DataModel) -> Option<CFrame> {
    const CFRAME: u32 = 1;
    const OBJECT_POSITION: u32 = 2;
    const OBJECT_CFRAME: u32 = 3;
    let own = || {
        camera(of)
            .and_then(|camera| frame_of(of, camera))
            .unwrap_or(CFrame::IDENTITY)
    };
    let set = shared.sound.listener.borrow().clone();
    let of_place = || {
        let read = of.read(of.service("SoundService")?);
        let kind = read.item("ListenerType", 0);
        let what = match kind {
            CFRAME => read.value("ListenerCFrame"),
            _ => read.value("ListenerObject"),
        };
        Some((kind, what.unwrap_or(Value::Nil)))
    };
    let (kind, what) = set.or_else(of_place).unwrap_or((0, Value::Nil));
    let object = || match &what {
        Value::Instance(Some(object)) if of.contains(*object) => frame_of(of, *object),
        _ => None,
    };
    match (kind, &what) {
        (CFRAME, Value::CFrame(frame)) => Some(*frame),
        (OBJECT_POSITION, _) => Some(CFrame {
            position: object()?.position,
            ..own()
        }),
        (OBJECT_CFRAME, _) => object(),
        _ => Some(own()),
    }
}

/// The ways a sound fades between two distances.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fading {
    Inverse,
    Linear,
    LinearSquare,
    InverseTapered,
}

impl Fading {
    /// By its number in `Enum.RollOffMode`.
    pub(super) fn of_sound(mode: u32) -> Fading {
        match mode {
            1 => Fading::Linear,
            2 => Fading::LinearSquare,
            3 => Fading::InverseTapered,
            _ => Fading::Inverse,
        }
    }

    /// By its number in `Enum.DistanceAttenuationMode`: none for `Custom`.
    fn of_emitter(mode: u32) -> Option<Fading> {
        Some(match mode {
            1 => Fading::InverseTapered,
            2 => Fading::Linear,
            3 => Fading::LinearSquare,
            4 => Fading::Inverse,
            _ => return None,
        })
    }

    /// How loud it leaves a sound so far away. `steeper` is how much faster than the
    /// distance alone says it fades.
    pub(super) fn gain(self, distance: f32, [least, most]: [f32; 2], steeper: f32) -> f32 {
        if distance <= least {
            return 1.0;
        }
        if distance >= most {
            return 0.0;
        }
        let as_far = least + (distance - least) * steeper.max(0.0);
        let inverse = || least / as_far;
        let linear = || ((most - as_far) / (most - least)).clamp(0.0, 1.0);
        match self {
            Fading::Inverse => inverse(),
            Fading::Linear => linear(),
            Fading::LinearSquare => linear() * linear(),
            Fading::InverseTapered => inverse().min(linear() * linear()),
        }
    }
}

/// Where a `Sound` is heard from and how it fades, as it was when last looked at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Source {
    pub(super) frame: CFrame,
    /// How large what it is in is, for a sound that fills its part.
    size: Option<Vector>,
    fading: Fading,
    within: [f32; 2],
}

impl Source {
    /// How a `Sound` that is heard from a place is heard; none for one that is everywhere.
    pub(super) fn of(of: &DataModel, sound: InstanceId) -> Option<Source> {
        let holder = source_of(of, sound)?;
        let read = of.read(sound);
        let service = of.service("SoundService");
        let fills = service.is_some_and(|service| {
            of.read(service).item_name("VolumetricAudio").as_deref() == Some("Enabled")
        });
        let size = (fills && is(of, holder, "Part"))
            .then(|| of.read(holder).finite_vector("Size"))
            .flatten()
            .map(|size| PartShape::of(of, holder).extent(size));
        Some(Source {
            frame: frame_of(of, holder)?,
            size,
            fading: Fading::of_sound(read.item("RollOffMode", 0)),
            within: [
                read.number("RollOffMinDistance", 10.0).max(0.0),
                read.number("RollOffMaxDistance", 10_000.0).max(0.0),
            ],
        })
    }

    /// The nearest place to `ear` it is heard from, and how much of what is round the
    /// listener it fills, in degrees to each side.
    fn nearest(&self, ear: Vector) -> (Vector, f32) {
        let Some(size) = self.size else {
            let away = length(sub(self.frame.position, ear));
            return (self.frame.position, spread(away));
        };
        let own = self.frame.point_to_object(ear);
        let nearest: Vector = std::array::from_fn(|i| own[i].clamp(-size[i] / 2.0, size[i] / 2.0));
        let away = length(sub(own, nearest));
        // Within it, it is all round.
        let half = length(size) / 2.0;
        let wide = if away <= 0.0 {
            180.0
        } else {
            2.0 * (half / away).atan().to_degrees()
        };
        let point = self.frame.point_to_world(nearest);
        (point, wide.max(spread(away)).min(180.0))
    }

    /// How a listener hears it.
    pub(super) fn heard(&self, ear: &CFrame, steeper: f32) -> Place {
        let (point, spread) = self.nearest(ear.position);
        let away = sub(point, ear.position);
        Place {
            gain: self.fading.gain(length(away), self.within, steeper),
            direction: ear.vector_to_object(away),
            spread,
            muffled: None,
        }
    }
}

/// How wide a sound so near is, in degrees to each side.
pub(super) fn spread(away: f32) -> f32 {
    if away <= 0.0 {
        180.0
    } else {
        2.0 * (1.0 / away).atan().to_degrees()
    }
}

/// A volume that goes with a distance or an angle, by the points between which it is even.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Curve(Vec<[f32; 2]>);

impl Curve {
    /// The curve a property holds: a byte that says how it is written, then each point.
    pub(super) fn read(of: &DataModel, id: InstanceId, property: &str) -> Curve {
        let bytes = of.read(id).bytes(property).unwrap_or_default();
        let four = |at: &[u8]| f32::from_le_bytes(std::array::from_fn(|i| at[i]));
        let points = bytes.get(1..).unwrap_or_default().chunks_exact(8);
        let points = points.map(|point| [four(&point[..4]), four(&point[4..])]);
        Curve::of(points.collect())
    }

    /// The curve through some points, in any order.
    pub(super) fn of(mut points: Vec<[f32; 2]>) -> Curve {
        points.retain(|point| point.iter().all(|number| number.is_finite()));
        points.sort_by(|a, b| a[0].total_cmp(&b[0]));
        Curve(points)
    }

    pub(super) fn write(&self) -> Value {
        let mut bytes = vec![0];
        for number in self.0.iter().flatten() {
            bytes.extend(number.to_le_bytes());
        }
        Value::Bytes(bytes.into())
    }

    pub(super) fn points(&self) -> &[[f32; 2]] {
        &self.0
    }

    /// The volume at a distance or an angle, or `otherwise` for a curve of no points.
    fn at(&self, x: f32, otherwise: f32) -> f32 {
        let after = self.0.partition_point(|point| point[0] <= x);
        match (
            after.checked_sub(1).map(|at| self.0[at]),
            self.0.get(after).copied(),
        ) {
            (Some([x0, y0]), Some([x1, y1])) => {
                y0 + (y1 - y0) * (x - x0) / (x1 - x0).max(f32::MIN_POSITIVE)
            }
            (Some([_, y]), None) | (None, Some([_, y])) => y,
            (None, None) => otherwise,
        }
    }
}

/// The instance an emitter or a listener is where: its parent, or another it names.
fn holder(of: &DataModel, id: InstanceId) -> Option<InstanceId> {
    let read = of.read(id);
    if read.item("PositionType", 0) == 1 {
        read.instance("PositionInstance")
            .filter(|named| of.contains(*named))
    } else {
        of.parent(id).ok()?
    }
}

/// Where an `AudioEmitter` or an `AudioListener` is, if it is anywhere.
pub(super) fn place_of(of: &DataModel, id: InstanceId) -> Option<CFrame> {
    let holder = holder(of, id)?;
    super::in_game(of, holder)
        .then(|| frame_of(of, holder))
        .flatten()
}

/// The part an emitter or a listener is in, which is in nobody's way.
pub(super) fn part_of(of: &DataModel, id: InstanceId) -> Option<InstanceId> {
    let mut at = holder(of, id);
    while let Some(id) = at {
        if is(of, id, "BasePart") {
            return Some(id);
        }
        at = of.parent(id).ok()?;
    }
    None
}

/// Whether an emitter and a listener are of one group.
pub(super) fn interact(of: &DataModel, emitter: InstanceId, listener: InstanceId) -> bool {
    let group = |id| {
        of.read(id)
            .text("AudioInteractionGroup")
            .unwrap_or_default()
    };
    group(emitter) == group(listener)
}

/// How an `AudioListener` hears an `AudioEmitter`, before anything in the way; none where
/// one of them is nowhere, or they are of two groups.
pub(super) fn audible(of: &DataModel, emitter: InstanceId, listener: InstanceId) -> Option<Place> {
    if !interact(of, emitter, listener) {
        return None;
    }
    let (from, ear) = (place_of(of, emitter)?, place_of(of, listener)?);
    let away = sub(from.position, ear.position);
    let distance = length(away);
    let read = of.read(emitter);
    let fades = match Fading::of_emitter(read.item("DistanceAttenuationMode", 0)) {
        Some(fading) => {
            let within = read.range("DistanceAttenuationBounds", [NEAR, 10_000.0]);
            fading.gain(distance, within, 1.0)
        }
        None => {
            Curve::read(of, emitter, "DistanceAttenuation").at(distance, NEAR / distance.max(NEAR))
        }
    };
    let ends = Curve::read(of, listener, "DistanceAttenuation").at(distance, 1.0);
    let turned = |id: InstanceId, frame: &CFrame, way: Vector| {
        let curve = Curve::read(of, id, "AngleAttenuation");
        // At one place, one is in front of the other.
        let cos = if distance > 0.0 {
            dot(frame.look_vector(), scale(way, 1.0 / distance))
        } else {
            1.0
        };
        curve.at(cos.clamp(-1.0, 1.0).acos().to_degrees(), 1.0)
    };
    let gain =
        fades * ends * turned(emitter, &from, scale(away, -1.0)) * turned(listener, &ear, away);
    Some(Place {
        gain,
        direction: ear.vector_to_object(away),
        spread: spread(distance),
        muffled: None,
    })
}

/// How sounds and their listener move, for the Doppler effect.
#[derive(Debug, Default)]
pub(crate) struct Motion {
    ear: Option<Vector>,
    /// Where each sound that is heard from a place was, and what its pitch is times.
    sounds: BTreeMap<InstanceId, (Vector, f64)>,
}

impl Motion {
    /// What the pitch of a sound is times for how it moves.
    pub(super) fn pitch(&self, sound: InstanceId) -> f64 {
        self.sounds.get(&sound).map_or(1.0, |(_, pitch)| *pitch)
    }
}

/// Follows what moved in a step of `dt` seconds. Only a side that hears its sounds does.
pub(super) fn follow(shared: &Shared, dt: f64) {
    let state = &shared.sound;
    if !state.heard.get() || dt <= 0.0 {
        return;
    }
    let of = shared.model.borrow();
    let read = of.service(super::SERVICE).map(|service| of.read(service));
    let number = |name: &str, otherwise: f32| {
        let number = read.as_ref().map(|read| read.number(name, otherwise));
        number.unwrap_or(otherwise).max(0.0)
    };
    let of_sound = SPEED_OF_SOUND * number("DistanceFactor", 3.33);
    let times = number("DopplerScale", 1.0);
    let mut motion = state.motion.borrow_mut();
    let ear = listener(shared, &of).map(|frame| frame.position);
    let velocity = |now: Vector, before: Option<Vector>| {
        let moved = before.map(|before| scale(sub(now, before), 1.0 / dt as f32));
        // What is faster than that was put somewhere else.
        moved
            .filter(|velocity| length(*velocity) < of_sound)
            .unwrap_or_default()
    };
    let ears = ear.map(|now| (now, velocity(now, motion.ear)));
    let mut sounds = BTreeMap::new();
    for (&id, record) in state.records.borrow().iter() {
        if !record.playing || !record.inside || !is(&of, id, SOUND) {
            continue;
        }
        let holder = source_of(&of, id).and_then(|holder| frame_of(&of, holder));
        let Some(now) = holder.map(|frame| frame.position) else {
            continue;
        };
        let own = velocity(now, motion.sounds.get(&id).map(|(was, _)| *was));
        let mut pitch = 1.0;
        if let Some((ear, ears)) = ears {
            let away = sub(ear, now);
            let distance = length(away);
            if distance > 0.1 && of_sound > 0.0 {
                let way = scale(away, 1.0 / distance);
                let past = |velocity| of_sound - times * dot(velocity, way);
                pitch = f64::from(past(ears) / past(own).max(of_sound * 0.05));
            }
        }
        sounds.insert(id, (now, pitch.clamp(PITCH[0], PITCH[1])));
    }
    *motion = Motion { ear, sounds };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_way_of_fading_is_as_the_reference_has_it() {
        let within = [10.0, 110.0];
        let at = |fading: Fading, distance| fading.gain(distance, within, 1.0);
        for fading in [
            Fading::Inverse,
            Fading::Linear,
            Fading::LinearSquare,
            Fading::InverseTapered,
        ] {
            assert_eq!(at(fading, 5.0), 1.0);
            assert_eq!(at(fading, 110.0), 0.0);
        }
        assert_eq!(at(Fading::Inverse, 40.0), 0.25);
        assert_eq!(at(Fading::Linear, 60.0), 0.5);
        assert_eq!(at(Fading::LinearSquare, 60.0), 0.25);
        assert_eq!(at(Fading::InverseTapered, 40.0), 0.25);
        assert!((at(Fading::InverseTapered, 100.0) - 0.01).abs() < 1e-6);
        assert_eq!(Fading::Inverse.gain(20.0, within, 3.0), 0.25);
    }

    #[test]
    fn a_curve_is_even_between_its_points_and_level_beyond_them() {
        let curve = Curve::of(vec![[20.0, 0.0], [10.0, 1.0]]);
        let at = |x| curve.at(x, 9.0);
        assert_eq!(
            [at(0.0), at(10.0), at(15.0), at(30.0)],
            [1.0, 1.0, 0.5, 0.0]
        );
        assert_eq!(Curve::default().at(3.0, 9.0), 9.0);
    }
}
