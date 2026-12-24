//! Breaking a part into pieces, and choosing where the pieces are.
//!
//! The points are a jittered grid, as the [public
//! guide](https://create.roblox.com/docs/parts/solid-modeling#fragment) says and gives
//! the numbers of.

use placewright_core::made::{middle_of, Made as Store};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};

use crate::make::{part_of, Class, Look};
use crate::{Made, Options, Outcome, Piece, TOO_MANY};

/// The most points a part is broken about. Each is a cut against its neighbours.
const MOST_SITES: usize = 4096;

/// The item of `CollisionFidelity` for a hull.
const HULL: u32 = 1;

/// The ball only within which a part is to break.
#[derive(Clone, Copy, Debug)]
pub struct Around {
    pub origin: [f32; 3],
    pub radius: f32,
}

/// Points in the world to break a part about.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sites {
    /// Those outside the ball, whose pieces stay one; `None` without a ball.
    pub outside: Option<Vec<[f32; 3]>>,
    pub each: Vec<[f32; 3]>,
}

/// `GeometryService:GenerateFragmentSites`. `random` gives numbers from 0 to 1.
pub fn sites(
    model: &DataModel,
    part: InstanceId,
    spacing: Option<f32>,
    around: Option<Around>,
    random: &mut dyn FnMut() -> f64,
) -> Result<Sites, String> {
    let piece = Piece::of(model.read(part))?;
    let size = piece.size;
    let middle = middle_of(model.read(part));
    let frame = piece
        .frame
        .with_position(piece.frame.point_to_world(middle));
    let spacing = spacing.unwrap_or_else(|| match around {
        Some(around) => around.radius * 0.5,
        None => (size[0] * size[1] * size[2] / 5.0).cbrt(),
    });
    if !(spacing.is_finite() && spacing > 0.0) {
        return Err("SiteSpacing and Radius have to be above 0".to_owned());
    }
    let (count, center) = match around {
        Some(around) => {
            let count = (around.radius * 2.0 / spacing).ceil() + 3.0;
            ([count; 3], frame.point_to_object(around.origin))
        }
        None => (size.map(|side| (side / spacing).ceil()), [0.0; 3]),
    };
    if count.iter().product::<f32>() > MOST_SITES as f32 {
        return Err(format!("there would be more than {MOST_SITES} sites"));
    }
    let counts = count.map(|n| n as usize);
    // The outer ring of a ball's grid strays less, so that the last pieces stay round.
    let ring = spacing * 0.5 * 0.866;
    let mut found = Sites {
        outside: around.map(|_| Vec::new()),
        each: Vec::new(),
    };
    let total = counts.iter().product::<usize>();
    for number in 0..total {
        let at = [
            number / (counts[1] * counts[2]),
            number / counts[2] % counts[1],
            number % counts[2],
        ];
        let outer = (0..3).any(|axis| at[axis] == 0 || at[axis] + 1 == counts[axis]);
        let stray = if outer && around.is_some() {
            ring
        } else {
            spacing * 0.5
        };
        let local = [0, 1, 2].map(|axis| {
            let start = center[axis] - count[axis] * spacing * 0.5 + spacing * 0.5;
            let jitter = (random() - 0.5) as f32 * 2.0 * stray;
            start + at[axis] as f32 * spacing + jitter
        });
        let world = frame.point_to_world(local);
        match (around, &mut found.outside) {
            (Some(around), Some(outside)) if away(world, around.origin) >= around.radius => {
                outside.push(world);
            }
            _ => found.each.push(world),
        }
    }
    Ok(found)
}

fn away(a: [f32; 3], b: [f32; 3]) -> f32 {
    placewright_core::value::vector::length(placewright_core::value::vector::sub(a, b))
}

/// Breaking one part about points: `GeometryService:FragmentAsync`.
#[derive(Clone, Debug)]
pub struct Fragments {
    piece: Piece,
    look: Look,
    /// The points of each piece, as the part sees them.
    groups: Vec<Vec<[f64; 3]>>,
    options: Options,
    is_grouped: bool,
}

impl Fragments {
    /// `groups` are the points of each piece, in the world. `is_grouped` tells that some
    /// were given as lists of their own: the pieces of one point are hulls then.
    pub fn new(
        model: &DataModel,
        part: InstanceId,
        groups: &[Vec<[f32; 3]>],
        is_grouped: bool,
        options: Options,
    ) -> Result<Fragments, String> {
        let piece = Piece::of(model.read(part))?;
        let count: usize = groups.iter().map(Vec::len).sum();
        if count == 0 {
            return Err("there are no sites to break the part about".to_owned());
        }
        if count > MOST_SITES {
            return Err(format!("there are more than {MOST_SITES} sites"));
        }
        let frame: CFrame = piece.frame;
        let own = |at: &[f32; 3]| frame.point_to_object(*at).map(f64::from);
        Ok(Fragments {
            look: Look::of(model, part, true),
            groups: groups
                .iter()
                .map(|group| group.iter().map(own).collect())
                .collect(),
            piece,
            options,
            is_grouped,
        })
    }

    /// Makes the pieces, each with the number of its group. As
    /// [`Work::run`](crate::Work::run) it may have to be run again.
    pub fn run(&self, model: &mut DataModel) -> Outcome<Vec<Made>> {
        let store = Store::of(model);
        store.tidy(model);
        let Some(solid) = self.piece.solid(&store)? else {
            return Ok(None);
        };
        let parts = solid.broken(&self.groups).ok_or(TOO_MANY)?;
        let hulls = Options {
            collision: Some(Value::Enum(placewright_core::value::EnumValue {
                enum_name: "CollisionFidelity".into(),
                value: HULL,
            })),
            ..self.options.clone()
        };
        let mut made = Vec::new();
        for (index, part) in parts.into_iter().enumerate() {
            let bodies = if self.options.split {
                part.split_whole()
            } else {
                vec![part]
            };
            let options = if self.is_grouped && self.groups[index].len() == 1 {
                &hulls
            } else {
                &self.options
            };
            for body in bodies.into_iter().filter(|body| !body.is_empty()) {
                let part = part_of(model, &store, body, Class::Mesh, &self.look, options)?;
                made.push(Made { part, index });
            }
        }
        Ok(Some(made))
    }
}
