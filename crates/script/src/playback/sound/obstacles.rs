//! What is between a sound and its listener, for a place that simulates it
//! (`SoundService.AcousticSimulationEnabled`): what a wall keeps back, the way round its
//! edge, and how much the walls round the listener echo.
//!
//! Rays find it out, a few in each frame, and what they find is moved to a little at a
//! time, so that a sound does not jump as it goes behind something.

use std::collections::BTreeMap;

use placewright_core::value::vector::{add, along, cross, direction, length, scale, sub};
use placewright_core::value::CFrame;
use placewright_core::world::{Filter, PartWorld};
use placewright_core::{DataModel, InstanceId};
use placewright_sound::mix::{Place, Reverb};

use super::space::Vector;

/// How many frames a ray's answer is good for, and how many pairs are asked for in one.
const LASTS: u64 = 6;
const EACH_FRAME: usize = 12;
/// How much of the way to what was found is gone in a frame.
const EASE: f32 = 0.25;
/// How loud something solid leaves a sound, and the frequency above which it takes it.
const THROUGH: f32 = 0.35;
const DULL: f32 = 700.0;
/// The frequency nothing is taken above.
const CLEAR: f32 = 20_000.0;
/// How far to each side of what is in the way a way round it is looked for, in studs.
const ROUND: [f32; 3] = [3.0, 8.0, 16.0];
/// How far a wall that echoes may be, in studs.
const WALLS: f32 = 150.0;

/// What of it a pair of a source and a listener has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Simulated {
    pub(super) occlusion: bool,
    pub(super) diffraction: bool,
    pub(super) reverb: bool,
}

impl Simulated {
    pub(super) fn any(self) -> bool {
        self.occlusion || self.reverb
    }

    /// What two sides both have.
    pub(super) fn and(self, other: Simulated) -> Simulated {
        Simulated {
            occlusion: self.occlusion && other.occlusion,
            diffraction: self.diffraction && other.diffraction,
            reverb: self.reverb && other.reverb,
        }
    }

    /// What an instance has where `whole` is what the place does. A setting of
    /// `Disabled` or `Enabled` is its own; `Default` is the place's.
    pub(super) fn of(model: &DataModel, id: InstanceId, whole: Simulated) -> Simulated {
        let read = model.read(id);
        // The older way to say no is a `SimulationFidelity` of `None`.
        let none = read.item("SimulationFidelity", 1) == 0;
        if none || !read.flag("AcousticSimulationEnabled", true) {
            return Simulated::default();
        }
        let own = |name: &str, whole: bool| match read.item_name(name).as_deref() {
            Some("Disabled") => false,
            Some("Enabled") => true,
            _ => whole,
        };
        Simulated {
            occlusion: own("OcclusionEnabled", whole.occlusion),
            diffraction: own("DiffractionEnabled", whole.diffraction),
            reverb: own("ReverbEnabled", whole.reverb),
        }
    }

    /// What the place does, if it does any of it.
    pub(super) fn place(model: &DataModel) -> Option<Simulated> {
        let read = model.read(model.service(super::SERVICE)?);
        read.flag("AcousticSimulationEnabled", false)
            .then(|| Simulated {
                occlusion: read.flag("OcclusionEnabled", true),
                diffraction: read.flag("DiffractionEnabled", true),
                reverb: read.flag("ReverbEnabled", true),
            })
    }
}

/// How a sound gets to its listener past what is in the way.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Way {
    gain: f32,
    /// The frequency it is dull above.
    clear: f32,
    /// Where it seems to come from, from the listener.
    from: Vector,
}

#[derive(Debug)]
struct Known {
    /// What was found, and what is heard on the way to it.
    found: Way,
    heard: Way,
    /// The frames it was found and last asked for in.
    found_at: u64,
    asked_at: u64,
}

/// The walls round a listener.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Walls {
    /// How much of what is round it they are, and how far they are.
    share: f32,
    away: f32,
}

#[derive(Debug, Default)]
pub(crate) struct Obstacles {
    frame: u64,
    asked: usize,
    pairs: BTreeMap<[InstanceId; 2], Known>,
    walls: BTreeMap<InstanceId, (Walls, Walls, u64)>,
}

/// The rays of one frame: the world they are cast in, and the parts they pass by.
pub(super) struct Rays<'a> {
    pub(super) world: &'a dyn PartWorld,
    pub(super) model: &'a DataModel,
    pub(super) past: &'a dyn Fn(InstanceId) -> bool,
}

impl Rays<'_> {
    /// Where the first thing between two points is.
    fn between(&self, from: Vector, to: Vector) -> Option<Vector> {
        let way = sub(to, from);
        let filter = Filter::past(self.past, true);
        let hit = self.world.cast(self.model, from, way, &filter)?;
        (hit.distance < length(way) - 0.05).then_some(hit.point)
    }

    /// How sound gets from one point to another.
    fn way(&self, from: Vector, ear: Vector, round: bool) -> Way {
        let straight = Way {
            gain: 1.0,
            clear: CLEAR,
            from: sub(from, ear),
        };
        let Some(hit) = self.between(from, ear) else {
            return straight;
        };
        let through = Way {
            gain: THROUGH,
            clear: DULL,
            ..straight
        };
        let Some(way) = direction(sub(ear, from)).filter(|_| round) else {
            return through;
        };
        let side = direction(cross(way, [0.0, 1.0, 0.0])).unwrap_or([1.0, 0.0, 0.0]);
        let up = cross(side, way);
        let whole = length(sub(ear, from));
        let mut best = through;
        for far in ROUND {
            for (across, over) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                let edge = add(hit, add(scale(side, across * far), scale(up, over * far)));
                if self.between(from, edge).is_some() || self.between(edge, ear).is_some() {
                    continue;
                }
                let longer = length(sub(edge, from)) + length(sub(ear, edge)) - whole;
                // The further round, the less gets there, and the less of the highs.
                let bent = 1.0 / (1.0 + longer / 8.0);
                let gain = THROUGH + (0.9 - THROUGH) * bent;
                if gain > best.gain {
                    best = Way {
                        gain,
                        clear: 1200.0 + 8000.0 * bent,
                        from: sub(edge, ear),
                    };
                }
            }
            if best != through {
                break;
            }
        }
        best
    }

    /// The walls round a point.
    fn walls(&self, ear: Vector) -> Walls {
        const COUNT: usize = 14;
        let (mut met, mut away) = (0, 0.0);
        for i in 0..COUNT {
            // Evenly all round, by the golden angle.
            let y = 1.0 - (2 * i + 1) as f32 / COUNT as f32;
            let (sin, cos) = (i as f32 * 2.399_963).sin_cos();
            let flat = (1.0 - y * y).sqrt();
            let end = along(ear, [cos * flat, y, sin * flat], WALLS);
            if let Some(hit) = self.between(ear, end) {
                met += 1;
                away += length(sub(hit, ear));
            }
        }
        Walls {
            share: met as f32 / COUNT as f32,
            away: away / met.max(1) as f32,
        }
    }
}

fn ease(from: f32, to: f32) -> f32 {
    from + (to - from) * EASE
}

impl Obstacles {
    /// Begins another frame, and forgets what was not asked for in the last few.
    pub(super) fn next_frame(&mut self) {
        self.frame += 1;
        self.asked = 0;
        let since = self.frame.saturating_sub(LASTS);
        self.pairs.retain(|_, known| known.asked_at >= since);
        self.walls.retain(|_, (_, _, at)| *at + 10 * LASTS > since);
    }

    /// Changes how a source is heard for what is in its way. `pair` names the source and
    /// its listener, `from` is where the source is.
    pub(super) fn pass(
        &mut self,
        rays: &Rays,
        pair: [InstanceId; 2],
        (from, ear): (Vector, &CFrame),
        round: bool,
        place: &mut Place,
    ) {
        let frame = self.frame;
        let known = self.pairs.get(&pair);
        let old = known.is_none_or(|known| known.found_at + LASTS <= frame);
        if old && self.asked < EACH_FRAME {
            self.asked += 1;
            let found = rays.way(from, ear.position, round);
            let known = self.pairs.entry(pair).or_insert(Known {
                found,
                heard: found,
                found_at: frame,
                asked_at: frame,
            });
            known.found = found;
            known.found_at = frame;
        }
        let Some(known) = self.pairs.get_mut(&pair) else {
            return;
        };
        let Known { found, heard, .. } = known;
        if known.asked_at != frame {
            known.asked_at = frame;
            heard.gain = ease(heard.gain, found.gain);
            heard.clear = ease(heard.clear.ln(), found.clear.ln()).exp();
            heard.from = std::array::from_fn(|i| ease(heard.from[i], found.from[i]));
        }
        place.gain *= heard.gain;
        if heard.clear < CLEAR * 0.95 {
            place.muffled = Some(heard.clear);
        }
        if place.spread < 179.0 {
            place.direction = ear.vector_to_object(heard.from);
        }
    }

    /// The echo of what is round a listener, and how loud it is.
    pub(super) fn echo(
        &mut self,
        rays: &Rays,
        id: InstanceId,
        ear: Vector,
    ) -> Option<(Reverb, f32)> {
        let frame = self.frame;
        let known = self.walls.get(&id);
        let old = known.is_none_or(|(_, _, at)| at + 4 * LASTS <= frame);
        if old && self.asked < EACH_FRAME {
            self.asked += 1;
            let found = rays.walls(ear);
            let heard = known.map_or(found, |(_, heard, _)| *heard);
            self.walls.insert(id, (found, heard, frame));
        }
        let (found, heard, _) = self.walls.get_mut(&id)?;
        heard.share = ease(heard.share, found.share);
        heard.away = ease(heard.away, found.away);
        let loud = heard.share * heard.share * 0.5;
        // By steps, as each change of a room is heard.
        let near = (heard.away / 5.0).round() * 5.0;
        (loud > 0.02).then(|| {
            let room = Reverb {
                decay: (0.3 + near * 0.03 * heard.share.powi(2)).clamp(0.2, 5.0),
                early: (near / 1000.0).clamp(0.002, 0.1),
                late: (near / 800.0).clamp(0.003, 0.1),
                dry: -80.0,
                wet: 0.0,
                high_cut: 8000.0,
                ..Reverb::default()
            };
            (room, loud)
        })
    }
}
