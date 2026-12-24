//! The client's own character: which it is, and the flash as it dies.

use placewright_core::humanoid::{self, HumanoidState, CLASS as HUMANOID, ROOT_PART_NAME};
use placewright_core::{DataModel, InstanceId};

use crate::Client;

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

    /// The root part of the client's own character, if it lives and no seat has it.
    pub(crate) fn own_loose_root(&self, model: &DataModel) -> Option<InstanceId> {
        let (character, humanoid) = self.own_living(model)?;
        let root = model.find_first_child(character, ROOT_PART_NAME).ok()??;
        humanoid::seated_frame(model, humanoid, root)
            .is_none()
            .then_some(root)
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
