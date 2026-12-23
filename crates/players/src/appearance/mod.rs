//! What a character looks like: its colours, its size, what it wears.
//!
//! - [`body`] knows the parts of a body, and colours them as `BodyColors` says.
//! - [`attachments`] gives our default rig the attachments a body has.
//! - [`accessories`] hangs an `Accessory` on the attachment it is made for.
//! - [`scale`] sizes a body as the numbers in its `Humanoid` say.
//! - [`description`] reads and writes a `HumanoidDescription`, and [`dress`] puts one
//!   on a character.
//! - [`parts`] puts one limb in the place of another, and joins loose limbs up.
//!
//! What a description names by asset id is looked for among the models the host gave
//! with [`Appearance::add_asset`]; an image needs none, as it is drawn by its id.

pub(crate) mod accessories;
pub(crate) mod attachments;
pub mod body;
pub mod description;
pub(crate) mod dress;
pub(crate) mod parts;
pub(crate) mod scale;

use std::collections::BTreeMap;

use placewright_core::humanoid::CLASS as HUMANOID;
use placewright_core::{DataModel, InstanceId};

use body::Painted;

/// The class of what says how a character looks.
pub const DESCRIPTION: &str = "HumanoidDescription";

/// What is known of how people look.
#[derive(Debug, Default)]
pub(crate) struct Appearance {
    /// What each user chose, by user id: a `HumanoidDescription` out of the tree.
    chosen: BTreeMap<i64, InstanceId>,
    /// The game's own models, by asset id, each out of the tree.
    assets: BTreeMap<i64, InstanceId>,
    /// What a description put on each `Humanoid`'s character.
    worn: BTreeMap<InstanceId, Vec<InstanceId>>,
    /// The `BodyColors` that have been seen to.
    painted: BTreeMap<InstanceId, Painted>,
}

/// The character a `Humanoid` is in.
pub(crate) fn character_of(model: &DataModel, humanoid: InstanceId) -> Option<InstanceId> {
    model.parent(humanoid).ok().flatten()
}

/// The `Humanoid` of a character.
pub(crate) fn humanoid_of(model: &DataModel, character: InstanceId) -> Option<InstanceId> {
    model.find_first_child_of_class(character, HUMANOID).ok()?
}

impl Appearance {
    /// Gives the model that an asset id of the game's stands for. It stays as it is,
    /// and what is made from it is a copy.
    pub(crate) fn add_asset(&mut self, id: i64, template: InstanceId) {
        self.assets.insert(id, template);
    }

    /// What the user with that id chose, if anything.
    pub(crate) fn chosen(&self, model: &DataModel, user: i64) -> Option<InstanceId> {
        let chosen = self.chosen.get(&user).copied();
        chosen.filter(|chosen| model.contains(*chosen))
    }

    /// Keeps a copy of what the user with that id chose, in place of what it had.
    pub(crate) fn choose(
        &mut self,
        model: &mut DataModel,
        user: i64,
        description: InstanceId,
    ) -> Result<(), placewright_core::Error> {
        let copy = model.clone_tree(description)?;
        if let Some(old) = self.chosen.insert(user, copy) {
            let _ = model.destroy(old);
        }
        Ok(())
    }

    /// Forgets what the user with that id chose.
    pub(crate) fn forget(&mut self, model: &mut DataModel, user: i64) {
        if let Some(old) = self.chosen.remove(&user) {
            let _ = model.destroy(old);
        }
    }

    /// Sees to what scripts put into characters since the last step: accessories are
    /// hung, `BodyColors` colour the body, and the body takes the size its numbers say.
    pub(crate) fn step(&mut self, model: &mut DataModel) {
        self.worn.retain(|humanoid, _| model.contains(*humanoid));
        accessories::refresh(model);
        body::refresh(model, &mut self.painted);
        let humanoids: Vec<InstanceId> = model.instances_of(HUMANOID).collect();
        for humanoid in humanoids {
            let _ = scale::refresh(model, humanoid);
        }
    }
}
