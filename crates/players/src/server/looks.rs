//! How the players' characters look, for the host and for scripts.

use placewright_core::{DataModel, InstanceId, Value};

use super::{character_of, own_rig, tree, Error, Server};
use crate::appearance::{self, accessories, description, dress, parts};
use crate::spawn;

impl Server {
    /// How the player's next character looks: as the place's `StarterHumanoidDescription`
    /// says, or as the user of its `CharacterAppearanceId` chose. Nothing if the place
    /// brings its own character or the player is not to look as it chose.
    pub(super) fn look_of(&self, model: &DataModel, player: InstanceId) -> Option<InstanceId> {
        if spawn::has_own_character(model) {
            return None;
        }
        spawn::starter_description(model).or_else(|| {
            let read = model.read(player);
            let own = read.flag("CanLoadCharacterAppearance", true);
            let user = read.whole("CharacterAppearanceId", 0);
            own.then(|| self.looks.chosen(model, user))?
        })
    }

    /// Says how the user with that id chose to look: a `HumanoidDescription`, of which
    /// this keeps a copy. Each character the user's player is given from now on looks
    /// so, and scripts that ask for the user's description get it. A host calls it
    /// before [`load_first_character`](Self::load_first_character).
    pub fn set_appearance(
        &mut self,
        model: &mut DataModel,
        user: i64,
        description: InstanceId,
    ) -> Result<(), Error> {
        self.looks.choose(model, user, description).map_err(tree)
    }

    /// As [`set_appearance`](Self::set_appearance), from the properties of a
    /// `HumanoidDescription` that are not as usual. Fails if one is no such property.
    pub fn set_look(
        &mut self,
        model: &mut DataModel,
        user: i64,
        look: &[(String, Value)],
    ) -> Result<(), Error> {
        let made = model.create(appearance::DESCRIPTION).map_err(tree)?;
        let set = look
            .iter()
            .try_for_each(|(name, value)| model.set(made, name, value.clone()));
        let kept = set.and_then(|()| self.looks.choose(model, user, made));
        let _ = model.destroy(made);
        kept.map_err(tree)
    }

    /// Gives the model that one of the game's asset ids stands for: what a
    /// `HumanoidDescription` names by that id is copied from it.
    pub fn add_asset(&mut self, id: i64, template: InstanceId) {
        self.looks.add_asset(id, template);
    }

    /// `Players:GetHumanoidDescriptionFromUserId`: a copy of what the user chose. A user
    /// who chose nothing, or of whom nothing is known, looks as our own rig does.
    pub fn description_of(
        &mut self,
        model: &mut DataModel,
        user: i64,
    ) -> Result<InstanceId, Error> {
        if let Some(chosen) = self.looks.chosen(model, user) {
            return model.clone_tree(chosen).map_err(tree);
        }
        let rig = own_rig(&mut self.rig)?;
        let plain = dress::build(model, rig, false).map_err(tree)?;
        let described = appearance::humanoid_of(model, plain)
            .map(|humanoid| description::describe(model, humanoid));
        let _ = model.destroy(plain);
        match described {
            Some(described) => described.map_err(tree),
            None => Err(Error("the default rig has no Humanoid".to_owned())),
        }
    }

    /// `Players:CreateHumanoidModelFromDescription`: a character that looks as the
    /// description says, of the older kind if `classic`, out of the tree.
    pub fn build_model(
        &mut self,
        model: &mut DataModel,
        description: InstanceId,
        classic: bool,
    ) -> Result<InstanceId, Error> {
        let rig = own_rig(&mut self.rig)?;
        let character = dress::build(model, rig, classic).map_err(tree)?;
        if let Some(humanoid) = appearance::humanoid_of(model, character) {
            self.dress(model, humanoid, description, false)?;
        }
        placewright_rig::assemble_under(model, character);
        Ok(character)
    }

    /// `Humanoid:ApplyDescription`, or with `reset` `ApplyDescriptionReset`.
    pub fn dress(
        &mut self,
        model: &mut DataModel,
        humanoid: InstanceId,
        description: InstanceId,
        reset: bool,
    ) -> Result<(), Error> {
        let dressed = self.looks.dress(model, humanoid, description, reset);
        self.warnings.extend(dressed.map_err(tree)?);
        Ok(())
    }

    /// `Humanoid:AddAccessory`.
    pub fn add_accessory(
        &mut self,
        model: &mut DataModel,
        humanoid: InstanceId,
        accessory: InstanceId,
    ) -> Result<(), Error> {
        accessories::add(model, humanoid, accessory).map_err(tree)
    }

    /// `Humanoid:GetAccessories`: what its character wears.
    pub fn accessories(&self, model: &DataModel, humanoid: InstanceId) -> Vec<InstanceId> {
        let character = appearance::character_of(model, humanoid);
        character.map_or_else(Vec::new, |character| accessories::worn_by(model, character))
    }

    /// `Humanoid:ReplaceBodyPartR15`. Says whether there was a part of that name.
    pub fn replace_part(
        &mut self,
        model: &mut DataModel,
        humanoid: InstanceId,
        name: &str,
        part: InstanceId,
    ) -> Result<bool, Error> {
        parts::replace(model, humanoid, name, part).map_err(tree)
    }

    /// `Humanoid:BuildRigFromAttachments`.
    pub fn build_rig(&mut self, model: &mut DataModel, humanoid: InstanceId) -> Result<(), Error> {
        parts::build_rig(model, humanoid).map_err(tree)
    }

    /// `Player:ClearCharacterAppearance`.
    pub fn clear_appearance(
        &mut self,
        model: &mut DataModel,
        player: InstanceId,
    ) -> Result<(), Error> {
        match character_of(model, player) {
            Some(character) => dress::clear(model, character).map_err(tree),
            None => Ok(()),
        }
    }

    /// A script put something into a character, or changed something there, that says how
    /// it looks: the body follows at once.
    pub fn look_set(&mut self, model: &mut DataModel) {
        if !self.follows() {
            self.looks.step(model);
        }
    }
}
