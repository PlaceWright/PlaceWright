//! `Humanoid:MoveTo`: walking to a point, and telling when it is reached.

use std::collections::BTreeMap;

use placewright_core::humanoid;
use placewright_core::value::vector::sub;
use placewright_core::{DataModel, InstanceId, Value};

/// How long a character is given to reach the point, in seconds, as documented.
pub const WALK_SECONDS: f32 = 8.0;

/// How near over the ground counts as there, in studs.
pub const ARRIVAL: f32 = 1.0;

/// One walk to a point.
#[derive(Clone, Copy, Debug, Default)]
struct Errand {
    /// The number of the call it is for.
    request: i64,
    /// How much longer it has; none once it is over.
    left: Option<f32>,
    /// Whether it still walks. A `Move` another way ends that, not the wait.
    walks: bool,
}

/// The walks of every character, those another side moves included: each side tells its
/// own scripts how a walk ends.
#[derive(Debug, Default)]
pub(super) struct Errands(BTreeMap<InstanceId, Errand>);

impl Errands {
    /// One step of the walk of one character, if it is on one: `MoveToFinished` is
    /// queued if it ends. Gives the way to walk now, flat for one that does not swim,
    /// and no longer than 1.
    pub(super) fn step(
        &mut self,
        model: &mut DataModel,
        humanoid: InstanceId,
        root: InstanceId,
        dt: f32,
        ours: bool,
    ) -> Option<[f32; 3]> {
        let request = humanoid::walk_request(model, humanoid);
        let errand = self.0.entry(humanoid).or_default();
        if errand.request != request {
            *errand = Errand {
                request,
                left: Some(WALK_SECONDS),
                walks: true,
            };
            if ours {
                humanoid::set_walk_direction(model, humanoid, [0.0; 3]);
            }
        }
        let left = errand.left?;
        let at = model.read(root).cframe("CFrame")?.position;
        let way = sub(humanoid::walk_goal(model, humanoid), at);
        let distance = way[0].hypot(way[2]);
        let arrived = distance <= ARRIVAL;
        if arrived || left <= dt || !distance.is_finite() {
            errand.left = None;
            model.fire_named(humanoid, "MoveToFinished", &[Value::Bool(arrived)]);
            return None;
        }
        errand.left = Some(left - dt);
        let [x, _, z] = humanoid::walk_direction(model, humanoid);
        errand.walks &= x.hypot(z) <= 1e-4;
        errand.walks.then(|| {
            let speed = model.read(humanoid).number("WalkSpeed", 16.0).max(0.0);
            // The last step goes no further than the point.
            let share = (distance / (speed * dt).max(1e-3)).min(1.0) / distance;
            way.map(|n| n * share)
        })
    }

    /// Forgets every character but those.
    pub(super) fn keep(&mut self, there: impl Fn(InstanceId) -> bool) {
        self.0.retain(|humanoid, _| there(*humanoid));
    }
}
