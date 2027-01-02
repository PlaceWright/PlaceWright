//! What a character looks like: its colours, its size, what it wears.
//!
//! - [`body`] knows the parts of a body, and colours them as `BodyColors` says.
//! - [`attachments`] gives our default rig the attachments a body has.
//! - [`accessories`] hangs an `Accessory` on the attachment it is made for.
//! - [`scale`] sizes a body as the numbers in its `Humanoid` say.
//! - [`description`] reads and writes a `HumanoidDescription`, and [`dress`] puts one
//!   on a character.
//! - [`limits`] says how far its joints turn.
//! - [`look`] writes one as text and reads it back.
//! - [`offered`] is how the game's pack says people look.
//! - [`own`] is the hair, faces and clothes that are ours, and [`choice`] what a player
//!   may choose of those and of the game's, and what one chose.
//! - [`parts`] puts one limb in the place of another, and joins loose limbs up.
//!
//! What a description names by asset id is looked for among the models the host gave
//! with [`Appearance::add_asset`]; an image needs none, as it is drawn by its id.

pub(crate) mod accessories;
pub(crate) mod attachments;
pub mod body;
pub mod choice;
pub mod description;
pub(crate) mod dress;
pub(crate) mod limits;
pub mod look;
pub(crate) mod offered;
pub mod own;
pub(crate) mod parts;
pub(crate) mod scale;

use std::collections::{BTreeMap, BTreeSet};

use placewright_core::humanoid::CLASS as HUMANOID;
use placewright_core::{DataModel, InstanceId};

use body::Painted;

/// The class of what says how a character looks.
pub const DESCRIPTION: &str = "HumanoidDescription";

/// The name of each `Decal` on a head that is make-up.
pub const MAKEUP_DECAL: &str = "Makeup";

/// What is known of how people look.
#[derive(Debug, Default)]
pub(crate) struct Appearance {
    /// What each user chose, by user id: a `HumanoidDescription` out of the tree.
    chosen: BTreeMap<i64, InstanceId>,
    /// The game's own models, by asset id, each out of the tree.
    assets: BTreeMap<i64, InstanceId>,
    /// The ids that have no model.
    pub(crate) without: BTreeSet<i64>,
    /// Whether the host brings models as they are asked for, those that were, and those
    /// it has not been told of.
    pub(crate) fed: bool,
    asked: BTreeSet<i64>,
    pub(crate) wanted: Vec<i64>,
    /// How the game's pack says people look.
    pub(crate) offered: offered::Offered,
    /// What a description put on each `Humanoid`'s character.
    worn: BTreeMap<InstanceId, Vec<InstanceId>>,
    /// The `BodyColors` that have been seen to.
    painted: BTreeMap<InstanceId, Painted>,
    /// The `Humanoid`s in the world whose bodies' joints have been seen to.
    jointed: BTreeSet<InstanceId>,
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
        self.without.remove(&id);
        self.assets.insert(id, template);
    }

    /// Makes the models of the pieces of [ours](own) that a description names.
    fn add_own(
        &mut self,
        model: &mut DataModel,
        description: InstanceId,
    ) -> Result<(), placewright_core::Error> {
        for (id, _, _) in description::assets(model, description) {
            let piece = own::piece(id).filter(|_| !self.assets.contains_key(&id));
            if let Some(piece) = piece {
                let made = own::build(model, piece)?;
                self.assets.insert(id, made);
            }
        }
        Ok(())
    }

    /// The assets a description names whose model may still come.
    pub(crate) fn needs(&self, model: &DataModel, description: InstanceId) -> Vec<i64> {
        if !self.fed {
            return Vec::new();
        }
        let named = description::assets(model, description).into_iter();
        let mut ids: Vec<i64> = named.map(|(id, _, _)| id).collect();
        ids.retain(|id| {
            let is_here = self.assets.contains_key(id) || own::piece(*id).is_some();
            !is_here && !self.without.contains(id)
        });
        ids
    }

    /// Whether the models a description names have come, as far as they will. It asks for
    /// those that have not.
    pub(crate) fn is_ready(&mut self, model: &DataModel, description: InstanceId) -> bool {
        let needs = self.needs(model, description);
        for id in &needs {
            if self.asked.insert(*id) {
                self.wanted.push(*id);
            }
        }
        needs.is_empty()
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
        limits::refresh(model, &mut self.jointed, &humanoids);
        for humanoid in humanoids {
            let _ = scale::refresh(model, humanoid);
        }
    }
}
