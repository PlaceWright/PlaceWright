//! How the players' characters look, for the host and for scripts.

use placewright_core::{DataModel, InstanceId, Value};

use super::{character_of, own_rig, tree, Error, Server};
use crate::appearance::{self, accessories, description, dress, offered, parts};
use crate::spawn;

impl Server {
    /// How the player's next character looks: as the place's `StarterHumanoidDescription`
    /// says, or as the user of its `CharacterAppearanceId` chose. Nothing if the place
    /// brings its own character or the player is not to look as it chose.
    pub(super) fn look_of(
        &mut self,
        model: &mut DataModel,
        player: InstanceId,
    ) -> Option<InstanceId> {
        if spawn::has_own_character(model) {
            return None;
        }
        if let Some(starter) = spawn::starter_description(model) {
            return Some(starter);
        }
        let read = model.read(player);
        if !read.flag("CanLoadCharacterAppearance", true) {
            return None;
        }
        let user = read.whole("CharacterAppearanceId", 0);
        self.known_look(model, user)
    }

    /// How a user looks, if anything says: as it chose, or else as the game's pack says
    /// of that user or of everyone.
    fn known_look(&mut self, model: &mut DataModel, user: i64) -> Option<InstanceId> {
        let chosen = self.looks.chosen(model, user);
        chosen.or_else(|| self.looks.offered.of_user(model, user))
    }

    /// Says that the host brings the models of the game's own as they are asked for: a
    /// character waits for those its look names.
    pub fn wait_for_assets(&mut self) {
        self.looks.fed = true;
    }

    /// Says that the host is to bring what the game's pack says of how people look, with
    /// [`set_offered`](Self::set_offered). No character that looks as a player does is
    /// loaded by itself until then.
    pub fn wait_for_looks(&mut self) {
        self.looks.offered.coming = true;
    }

    /// Gives what the game's pack says of its assets, bundles and people, as text.
    pub fn set_offered(&mut self, list: &[u8]) {
        self.looks.offered = offered::Offered::read(list);
    }

    /// The assets first asked for since this was last called.
    pub fn take_wanted_assets(&mut self) -> Vec<i64> {
        std::mem::take(&mut self.looks.wanted)
    }

    /// Says that an asset id has no model.
    pub fn no_asset(&mut self, id: i64) {
        self.looks.without.insert(id);
    }

    /// The assets whose models a description waits for.
    pub fn needs(&self, model: &DataModel, description: InstanceId) -> Vec<i64> {
        self.looks.needs(model, description)
    }

    /// The assets whose models the player's next character waits for, when it is loaded
    /// with no description of its own.
    pub fn needs_to_load(&mut self, model: &mut DataModel, player: InstanceId) -> Vec<i64> {
        let look = self.look_of(model, player);
        look.map_or_else(Vec::new, |look| self.looks.needs(model, look))
    }

    /// Whether what the player's next character looks like is here.
    pub(super) fn is_ready(&mut self, model: &mut DataModel, player: InstanceId) -> bool {
        if self.looks.offered.coming || self.awaits_choice(model, player) {
            return false;
        }
        let look = self.look_of(model, player);
        look.is_none_or(|look| self.looks.is_ready(model, look))
    }

    /// `Players:GetHumanoidDescriptionFromOutfitId`: a copy of the description the game's
    /// pack has of an outfit.
    pub fn outfit(&mut self, model: &mut DataModel, id: i64) -> Result<InstanceId, Error> {
        match self.looks.offered.outfit(model, id) {
            Some(outfit) => model.clone_tree(outfit).map_err(tree),
            None => Err(Error(format!(
                "the outfit {id} is not among the game's own"
            ))),
        }
    }

    /// `Players:GetCharacterAppearanceAsync`: a `Model` of what a description has a
    /// character wear, out of the tree.
    pub fn worn_model(
        &mut self,
        model: &mut DataModel,
        description: InstanceId,
    ) -> Result<InstanceId, Error> {
        self.looks.worn_model(model, description).map_err(tree)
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
        if let Some(known) = self.known_look(model, user) {
            return model.clone_tree(known).map_err(tree);
        }
        // A client knows how the others here look by what their characters wear.
        if self.follows() {
            if let Some(worn) = self.worn_by_user(model, user) {
                return model.clone_tree(worn).map_err(tree);
            }
        }
        self.plain_look(model)
    }

    /// How our own rig looks, as a description out of the tree.
    pub(super) fn plain_look(&mut self, model: &mut DataModel) -> Result<InstanceId, Error> {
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

    /// Has a character of our own rig be as it was built, but for its size and what is on
    /// it.
    pub(super) fn as_new(
        &mut self,
        model: &mut DataModel,
        character: InstanceId,
    ) -> Result<(), Error> {
        let rig = own_rig(&mut self.rig)?;
        dress::as_new(model, rig, character).map_err(tree)
    }

    /// The description that the character of a user who is here wears.
    fn worn_by_user(&self, model: &DataModel, user: i64) -> Option<InstanceId> {
        let players = model.service("Players")?;
        let mut players = model.children(players).ok()?.into_iter();
        let player = players.find(|player| {
            let read = model.read(*player);
            read.is("Player") && read.whole("UserId", 0) == user
        })?;
        let humanoid = appearance::humanoid_of(model, character_of(model, player)?)?;
        description::applied(model, humanoid)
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
