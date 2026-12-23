//! Seats, teams and tools, as scripts use them.

use placewright_core::{DataModel, InstanceId};

use super::{character_of, tree, Error, Server};
use crate::request::Request;
use crate::teams;

impl Server {
    /// `Seat:Sit`: puts the character of the `Humanoid` in the seat.
    pub fn sit(
        &mut self,
        model: &mut DataModel,
        seat: InstanceId,
        humanoid: InstanceId,
    ) -> Result<(), Error> {
        if !self.follows() {
            self.seats.sit(model, seat, humanoid).map_err(tree)?;
        }
        Ok(())
    }

    /// A script set a property that says what team a player is on: the rest follows at
    /// once.
    pub fn team_set(&mut self, model: &mut DataModel) {
        self.teams.refresh(model, self.follows());
    }

    /// A script moved a tool: the hand it left or came to follows at once. On a side
    /// that follows, what the local player's own script does is asked of the server.
    pub fn tool_moved(&mut self, model: &mut DataModel, tool: InstanceId) {
        let follows = self.follows();
        if follows {
            let player = model.service("Players");
            let player = player.and_then(|players| model.read(players).instance("LocalPlayer"));
            let character = player.and_then(|player| character_of(model, player));
            let held = character.is_some_and(|of| self.held_tool(of) == Some(tool));
            let to = model.parent(tool).ok().flatten();
            if character.is_some() && to == character && !held {
                self.asked.push(Request::Equip(tool));
            } else if held && to.is_some() && to == model.service("Workspace") {
                self.asked.push(Request::Drop);
            } else if held && to != character {
                self.asked.push(Request::Unequip);
            }
        }
        self.tools.refresh(model, follows);
    }

    /// `Teams:RebalanceTeams`.
    pub fn rebalance_teams(&mut self, model: &mut DataModel) {
        teams::rebalance(model);
        self.teams.refresh(model, self.follows());
    }

    /// `Humanoid:EquipTool`.
    pub fn equip(
        &mut self,
        model: &mut DataModel,
        character: InstanceId,
        tool: InstanceId,
    ) -> Result<(), Error> {
        let follows = self.follows();
        if follows && model.parent(tool) != Ok(Some(character)) {
            self.asked.push(Request::Equip(tool));
        }
        self.tools
            .equip(model, character, tool, follows)
            .map_err(tree)
    }

    /// `Humanoid:UnequipTools`.
    pub fn unequip(&mut self, model: &mut DataModel, character: InstanceId) {
        let follows = self.follows();
        if follows {
            self.asked.push(Request::Unequip);
        }
        self.tools.unequip(model, character, follows);
    }

    /// The character lets go of the tool it holds, if that may be dropped.
    pub(crate) fn drop_tool(&mut self, model: &mut DataModel, character: InstanceId) {
        self.tools.drop_held(model, character);
    }

    /// The tool a character holds.
    pub fn held_tool(&self, character: InstanceId) -> Option<InstanceId> {
        self.tools.held_by(character)
    }

    /// Uses the tool, or stops: `Activated` or `Deactivated` fires if a character holds
    /// it and it is `Enabled`. Says whether it did.
    pub fn activate(&mut self, model: &mut DataModel, tool: InstanceId, on: bool) -> bool {
        let can = self.tools.is_held(tool) && model.read(tool).flag("Enabled", true);
        if can {
            let signal = if on { "Activated" } else { "Deactivated" };
            model.fire_named(tool, signal, &[]);
            if self.follows() {
                self.asked.push(if on {
                    Request::Activate(tool)
                } else {
                    Request::Deactivate(tool)
                });
            }
        }
        can
    }
}
