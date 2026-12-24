//! What the client moves itself as it is shown: between two steps, and its own character
//! as it dies.

use std::collections::BTreeMap;

use placewright_core::humanoid::{self, HumanoidState, CLASS as HUMANOID, ROOT_PART_NAME};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};

use crate::Client;

/// What moved further than this in one step, in studs, was put somewhere
/// and did not travel: it is shown where it is.
pub(crate) const FURTHEST_STEP: f32 = 20.0;

/// How many seconds the flash at the death of the client's own character takes to
/// come, and then to go.
const FLASH_IN_SECONDS: f64 = 0.1;
const FLASH_OUT_SECONDS: f64 = 0.5;

impl Client {
    /// The flash at the death of the client's own character, from 0, none, to 1: it
    /// comes as the character's `Humanoid` dies and is gone again a moment later. The
    /// host lays its red over the picture by it.
    pub fn dying(&self) -> f32 {
        let Some(seconds) = self.dead_for else {
            return 0.0;
        };
        let coming = seconds / FLASH_IN_SECONDS;
        let going = 1.0 - (seconds - FLASH_IN_SECONDS) / FLASH_OUT_SECONDS;
        coming.min(going).clamp(0.0, 1.0) as f32
    }

    /// Says how far the coming frame is into the step that is not yet due, from 0,
    /// the last step has only just run, to 1, the next is due. The frame then shows
    /// the client's own character and the loose parts it simulates that far from where
    /// they were before its last step to where that step put them, so that a display
    /// faster than the steps shows them moving evenly. Until it is said, a frame shows
    /// them where they are.
    pub fn set_into_next(&mut self, into_next: f64) {
        self.into_next = into_next.clamp(0.0, 1.0);
    }

    /// The client's own character and its `Humanoid`, dead or alive.
    fn own_humanoid(&self, model: &DataModel) -> Option<(InstanceId, InstanceId)> {
        let character = model.read(self.player?).instance("Character")?;
        let humanoid = model
            .find_first_child_of_class(character, HUMANOID)
            .ok()??;
        Some((character, humanoid))
    }

    /// As [`own_humanoid`](Self::own_humanoid), if it lives.
    pub(crate) fn own_living(&self, model: &DataModel) -> Option<(InstanceId, InstanceId)> {
        self.own_humanoid(model)
            .filter(|(_, humanoid)| humanoid::state(model, *humanoid) != HumanoidState::Dead)
    }

    /// The client's own character, if it lives: the model and its root part.
    fn own_character(&self) -> Option<(InstanceId, InstanceId)> {
        let model = self.runtime.model().borrow();
        let (character, _) = self.own_living(&model)?;
        let root = model.find_first_child(character, ROOT_PART_NAME).ok()??;
        Some((character, root))
    }

    /// The root part of the client's own character and where it is.
    pub(crate) fn own_root(&self) -> Option<(InstanceId, [f32; 3])> {
        let (_, root) = self.own_character()?;
        let at = self.runtime.model().borrow().read(root).cframe("CFrame")?;
        Some((root, at.position))
    }

    /// The client's own character, and how far back towards where it was before the last
    /// step it is shown: by the share of the step that has not passed yet.
    fn shown_back(&self) -> Option<(InstanceId, [f32; 3])> {
        if self.into_next >= 1.0 {
            return None;
        }
        let (character, root) = self.own_character()?;
        let (before, was) = self.before_step?;
        if root != before {
            return None;
        }
        let model = self.runtime.model().borrow();
        let now = model.read(root).cframe("CFrame")?;
        let back = 1.0 - self.into_next as f32;
        let offset = [0, 1, 2].map(|axis| (was[axis] - now.position[axis]) * back);
        let far = offset.iter().map(|n| n * n).sum::<f32>().sqrt();
        (far > 0.0 && far <= FURTHEST_STEP).then_some((character, offset))
    }

    /// The client's own character, if it sits, with its seat.
    fn own_seat(&self) -> Option<(InstanceId, InstanceId)> {
        let model = self.runtime.model().borrow();
        let (character, humanoid) = self.own_living(&model)?;
        Some((character, humanoid::seat_of(&model, humanoid)?))
    }

    /// Moves the loose parts the client simulates and the parts of its own character
    /// back towards where they were before the last step, and puts what is welded to any character where it is held
    /// now: the server's word of a welded part outside its character comes between
    /// steps, from where the server has them. The render step and the picture see them
    /// there; [`settle`](Self::settle) puts them back before anything else does.
    pub(crate) fn show_between(&mut self) {
        let mut shown: BTreeMap<InstanceId, CFrame> = BTreeMap::new();
        let seated = self.own_seat();
        let back = self.shown_back().filter(|_| seated.is_none());
        let mut model = self.runtime.model().borrow_mut();
        if self.into_next < 1.0 {
            for (part, was, put) in self.world.borrow().moved() {
                let far = [0, 1, 2].map(|axis| was.position[axis] - put.position[axis]);
                let far = far.iter().map(|n| n * n).sum::<f32>().sqrt();
                // One something else has moved since is shown where that put it.
                if far <= FURTHEST_STEP && model.read(*part).cframe("CFrame") == Some(*put) {
                    shown.insert(*part, was.lerp(put, self.into_next));
                }
            }
        }
        if let Some((character, seat)) = seated {
            // It is shown in its seat, wherever that is shown.
            let led = shown.get(&seat).copied();
            if let (Some(led), Some(at)) = (led, model.read(seat).cframe("CFrame")) {
                let moved = led * at.inverse();
                for part in model.descendants(character).unwrap_or_default() {
                    if !model.read(part).is("BasePart") {
                        continue;
                    }
                    if let Some(at) = model.read(part).cframe("CFrame") {
                        shown.insert(part, moved * at);
                    }
                }
            }
        }
        if let Some((character, offset)) = back {
            for part in model.descendants(character).unwrap_or_default() {
                if !model.read(part).is("BasePart") {
                    continue;
                }
                if let Some(at) = model.read(part).cframe("CFrame") {
                    let p = at.position;
                    let place = [p[0] + offset[0], p[1] + offset[1], p[2] + offset[2]];
                    shown.insert(part, at.with_position(place));
                }
            }
        }
        for (from, part, offset) in self.world.borrow().hanging() {
            if shown.contains_key(part) {
                continue;
            }
            let led = shown.get(from).copied();
            if let Some(from) = led.or_else(|| model.read(*from).cframe("CFrame")) {
                shown.insert(*part, from.times(offset));
            }
        }
        for (part, place) in shown {
            let Some(at) = model.read(part).cframe("CFrame") else {
                continue;
            };
            if at != place
                && model
                    .set_quietly(part, "CFrame", Value::CFrame(place))
                    .is_ok()
            {
                self.shown_between.push((part, at, place));
            }
        }
    }

    /// Puts the parts [`show_between`](Self::show_between) moved back where the
    /// simulation has them. One that a script moved meanwhile keeps the move.
    pub(crate) fn settle(&mut self) {
        if self.shown_between.is_empty() {
            return;
        }
        let mut model = self.runtime.model().borrow_mut();
        for (part, at, shown) in self.shown_between.drain(..) {
            let Some(now) = model.read(part).cframe("CFrame") else {
                continue;
            };
            let settled = if now == shown {
                at
            } else {
                // Moved or turned in the render step: the same change, from where
                // the simulation had the part.
                let moved = [0, 1, 2].map(|axis| now.position[axis] - shown.position[axis]);
                let p = at.position;
                let turned = now.rotation != shown.rotation;
                let turn = if turned { now } else { at };
                turn.with_position([p[0] + moved[0], p[1] + moved[1], p[2] + moved[2]])
            };
            let _ = model.set_quietly(part, "CFrame", Value::CFrame(settled));
        }
    }

    /// Whether the client's own player has a character whose `Humanoid` is dead.
    pub(crate) fn is_dead(&self) -> bool {
        let model = self.runtime.model().borrow();
        self.own_humanoid(&model).is_some_and(|(_, humanoid)| {
            let health = model.read(humanoid).any_number("Health");
            humanoid::state(&model, humanoid) == HumanoidState::Dead
                || health.is_some_and(|health| health <= 0.0)
        })
    }
}
