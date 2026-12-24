//! Which attachments, constraints and welds of a part go on to what was made of it:
//! `GeometryService:CalculateConstraintsToPreserve`.

use placewright_core::constraint::{constraints_of, seat, ATTACHMENT};
use placewright_core::made::Made as Store;
use placewright_core::mechanism::PARTS_ONLY;
use placewright_core::{DataModel, InstanceId};
use placewright_mesh::{Join, Solid};

use crate::form::fills;
use crate::Piece;

/// How near two parts are that a weld is taken to hold together, in studs.
const TOUCHES: f32 = 0.05;

/// The items of `WeldConstraintPreserve`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Welds {
    All,
    None,
    #[default]
    Touching,
}

/// What to keep.
#[derive(Clone, Copy, Debug)]
pub struct Keep {
    /// How much further from the surface an attachment may come to be, in studs.
    pub tolerance: f64,
    pub welds: Welds,
    /// Whether attachments no constraint uses are let go.
    pub drops_unused: bool,
}

impl Default for Keep {
    fn default() -> Keep {
        Keep {
            tolerance: 0.1,
            welds: Welds::default(),
            drops_unused: true,
        }
    }
}

/// One thing of the part, and the new part it is to go to, `None` for one to drop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    Attachment {
        attachment: InstanceId,
        constraint: Option<InstanceId>,
        to: Option<InstanceId>,
    },
    Weld {
        weld: InstanceId,
        to: Option<InstanceId>,
        ends: [Option<InstanceId>; 2],
    },
    NoCollision {
        constraint: InstanceId,
        to: Option<InstanceId>,
        ends: [Option<InstanceId>; 2],
    },
}

/// A new part and its solid as the first part sees it.
struct Target {
    part: InstanceId,
    solid: Solid,
}

/// Says what to do with each attachment, constraint and weld of `source` now that
/// `made` stand in its place.
pub fn constraints_to_preserve(
    model: &DataModel,
    source: InstanceId,
    made: &[InstanceId],
    keep: Keep,
) -> Result<Vec<Kept>, String> {
    let store = Store::of(model);
    let main = Piece::of(model.read(source))?;
    let boxed = |piece: &Piece| fills(&Solid::block(), piece.size);
    // The operation had every mesh it needed, so those are here.
    let own = main.solid(&store)?.unwrap_or_else(|| boxed(&main));
    let mut targets = Vec::new();
    for part in made {
        let piece = Piece::of(model.read(*part))?;
        let solid = piece.seen_from(&main.frame, &store)?;
        let solid = solid.unwrap_or_else(|| boxed(&piece));
        targets.push(Target { part: *part, solid });
    }
    let mut kept = Vec::new();
    for attachment in model.descendants(source).unwrap_or_default() {
        if model.is_a(attachment, ATTACHMENT) != Ok(true) {
            continue;
        }
        let Some((Some(on), place)) = seat(model, attachment) else {
            continue;
        };
        // One in an attachment goes where that goes, one in another part is that one's.
        if on != source || model.parent(attachment) != Ok(Some(source)) {
            continue;
        }
        let at = place.position.map(f64::from);
        let near = targets
            .iter()
            .map(|target| (target.solid.distance(at), target.part))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let to = near.filter(|(far, _)| (far - own.distance(at)).abs() <= keep.tolerance);
        let to = to.map(|(_, part)| part);
        let constraints = constraints_of(model, attachment);
        if constraints.is_empty() {
            kept.push(Kept::Attachment {
                attachment,
                constraint: None,
                to: to.filter(|_| !keep.drops_unused),
            });
        }
        kept.extend(constraints.into_iter().map(|constraint| Kept::Attachment {
            attachment,
            constraint: Some(constraint),
            to,
        }));
    }
    for class in ["WeldConstraint", PARTS_ONLY] {
        for joint in model.instances_of(class) {
            let end = |name: &str| model.read(joint).instance(name);
            let ends = [end("Part0"), end("Part1")];
            if !ends.contains(&Some(source)) {
                continue;
            }
            let moved = |to: InstanceId| {
                let moved = |end: Option<InstanceId>| match end {
                    Some(part) if part == source => Some(to),
                    other => other,
                };
                ends.map(moved)
            };
            if class == PARTS_ONLY {
                kept.extend(targets.iter().map(|target| Kept::NoCollision {
                    constraint: joint,
                    to: Some(target.part),
                    ends: moved(target.part),
                }));
                continue;
            }
            if keep.welds == Welds::None {
                continue;
            }
            let other = ends.into_iter().flatten().find(|part| *part != source);
            let other = other.and_then(|part| Piece::of(model.read(part)).ok());
            let other = match &other {
                Some(piece) => {
                    let solid = piece.seen_from(&main.frame, &store).ok().flatten();
                    solid.unwrap_or_else(|| boxed(piece))
                }
                None => Solid::default(),
            };
            let mut to: Vec<InstanceId> = targets
                .iter()
                .filter(|target| touch(&target.solid, &other))
                .map(|target| target.part)
                .collect();
            if to.is_empty() && keep.welds == Welds::All {
                let (low, high) = other.bounds();
                let at = [0, 1, 2].map(|axis| (low[axis] + high[axis]) / 2.0);
                let nearest = targets.iter().min_by(|a, b| {
                    let far = |target: &Target| target.solid.distance(at);
                    far(a).total_cmp(&far(b))
                });
                to.extend(nearest.map(|target| target.part));
            }
            kept.extend(to.into_iter().map(|part| Kept::Weld {
                weld: joint,
                to: Some(part),
                ends: moved(part),
            }));
        }
    }
    Ok(kept)
}

/// Whether two solids meet, or nearly.
fn touch(one: &Solid, other: &Solid) -> bool {
    let (low, high) = one.bounds();
    let size = [0, 1, 2].map(|axis| (high[axis] - low[axis]) as f32 + TOUCHES * 2.0);
    let middle = [0, 1, 2].map(|axis| ((low[axis] + high[axis]) / 2.0) as f32);
    let grown = crate::form::moved(&fills(one, size), middle);
    let both = grown.join(other, Join::Intersect);
    // Too many faces to tell by are the faces of both.
    both.is_none_or(|both| !both.is_empty())
}
