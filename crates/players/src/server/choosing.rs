//! What each player's client says its player chose to look like. See
//! [`choice`](crate::appearance::choice).

use placewright_core::{DataModel, InstanceId};

use super::{character_of, Server};
use crate::appearance::{self, choice, description};
use crate::request::Request;
use crate::spawn;

/// How long a player who joined has no character while its client has not said what it
/// chose, in seconds.
const WAITS: f64 = 3.0;

/// What is known of one player's choice.
#[derive(Debug)]
pub(super) struct Choosing {
    joined: f64,
    has_told: bool,
    /// What the client said last, until a step takes it.
    said: Option<String>,
    /// Whether the character is to be dressed as chosen now.
    is_due: bool,
    /// The character that was given its look by itself, and the description it has of
    /// that: once a script gives it another, that stays.
    dressed: Option<(InstanceId, Option<InstanceId>)>,
}

impl Choosing {
    pub(super) fn new(joined: f64) -> Choosing {
        Choosing {
            joined,
            has_told: false,
            said: None,
            is_due: false,
            dressed: None,
        }
    }
}

/// The description a character has on.
fn worn(model: &DataModel, character: InstanceId) -> Option<InstanceId> {
    description::applied(model, appearance::humanoid_of(model, character)?)
}

impl Server {
    /// What players may choose to look like in this game, if they choose.
    pub fn offer(&self) -> Option<&choice::Offer> {
        self.looks.offered.offer.as_ref()
    }

    /// Whether what the player with this `Player` chooses is what its characters show:
    /// the place neither brings its own character nor says how everyone looks.
    pub fn wears_choice(&self, model: &DataModel, player: InstanceId) -> bool {
        self.offer().is_some()
            && !spawn::has_own_character(model)
            && spawn::starter_description(model).is_none()
            && model.read(player).flag("CanLoadCharacterAppearance", true)
    }

    /// On a side that follows a server: tells it what the player here chose, as
    /// [`Choice::write`](choice::Choice::write) has it, or nothing if it has not yet.
    pub fn tell_choice(&mut self, text: String) {
        self.asked.push(Request::Look(text));
    }

    pub(crate) fn hear_choice(&mut self, player: InstanceId, text: String) {
        if let Some(entry) = self.players.iter_mut().find(|e| e.player == player) {
            entry.choosing.has_told = true;
            entry.choosing.said = Some(text);
        }
    }

    /// Whether the player's first character waits for what its client has to say.
    pub(super) fn awaits_choice(&self, model: &DataModel, player: InstanceId) -> bool {
        let entry = self.players.iter().find(|entry| entry.player == player);
        entry.is_some_and(|entry| {
            let choosing = &entry.choosing;
            let waits = !choosing.has_told || choosing.said.is_some();
            waits && self.time < choosing.joined + WAITS && self.wears_choice(model, player)
        })
    }

    /// Notes the character that was dressed by itself, or that none was.
    pub(super) fn dressed_as_chosen(
        &mut self,
        model: &DataModel,
        player: InstanceId,
        character: Option<InstanceId>,
    ) {
        if let Some(entry) = self.players.iter_mut().find(|e| e.player == player) {
            entry.choosing.is_due = false;
            entry.choosing.dressed = character.map(|id| (id, worn(model, id)));
        }
    }

    /// Takes what clients said since the last step, and dresses the characters of those
    /// players whose look has come.
    pub(super) fn take_choices(&mut self, model: &mut DataModel) {
        if self.looks.offered.coming {
            return;
        }
        for at in 0..self.players.len() {
            let player = self.players[at].player;
            let said = self.players[at].choosing.said.take();
            if let Some(text) = said.filter(|text| !text.is_empty()) {
                let user = model.read(player).whole("UserId", 0);
                match self.looks.offered.chosen(model, &text) {
                    Some(chosen) => {
                        let _ = self.looks.choose(model, user, chosen);
                        let _ = model.destroy(chosen);
                    }
                    None => self.looks.forget(model, user),
                }
                self.players[at].choosing.is_due = true;
            }
            if !self.players[at].choosing.is_due || !self.is_ready(model, player) {
                continue;
            }
            self.players[at].choosing.is_due = false;
            let _ = self.dress_as_chosen(model, player);
        }
    }

    /// Dresses the character a player has as the player chose, unless a script has given
    /// it a look since.
    fn dress_as_chosen(&mut self, model: &mut DataModel, player: InstanceId) -> Option<()> {
        let character = character_of(model, player)?;
        let entry = self.players.iter().find(|entry| entry.player == player)?;
        if entry.choosing.dressed != Some((character, worn(model, character))) {
            return None;
        }
        let humanoid = appearance::humanoid_of(model, character)?;
        if self.health.is_dead(humanoid) {
            return None;
        }
        let made = match self.look_of(model, player) {
            Some(_) => None,
            // It took back all it chose.
            None => Some(self.plain_look(model).ok()?),
        };
        let look = made.or_else(|| self.look_of(model, player))?;
        // What was chosen before and is no more gives way to what the rig has of its own.
        let _ = self.as_new(model, character);
        let _ = self.dress(model, humanoid, look, false);
        if let Some(made) = made {
            let _ = model.destroy(made);
        }
        self.dressed_as_chosen(model, player, Some(character));
        Some(())
    }
}
