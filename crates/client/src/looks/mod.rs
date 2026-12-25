//! How the client's player chose to look: a panel to choose in, shown the first time the
//! player is in a game that offers a choice and again when the menu asks, and what is told
//! to the server and kept on the machine of it.

mod panel;

use placewright_core::{DataModel, InstanceId};
use placewright_players::appearance::choice::Choice;

use crate::Client;
use panel::{Did, Panel};

#[derive(Default)]
pub(crate) struct Looks {
    /// What the host kept of an earlier play, as text.
    kept: Option<String>,
    /// Whether the server has been told what there was at the start.
    has_told: bool,
    choice: Choice,
    /// Whether `choice` has been read from what was kept.
    is_read: bool,
    /// Whether the panel has been shown by itself, or need not be.
    was_shown: bool,
    panel: Option<Panel>,
    /// What the host is to keep.
    to_keep: Option<String>,
}

impl Client {
    /// Gives the client what the player chose to look like in an earlier play, as
    /// [`take_look`](Self::take_look) gave it; `None` on a first play, and then the
    /// player is asked, if the game offers a choice. The host does it before the client
    /// joins.
    pub fn set_look(&mut self, kept: Option<String>) {
        self.looks.was_shown = kept.is_some();
        self.looks.kept = kept;
    }

    /// What the player has just chosen to look like, for the host to keep until the next
    /// play.
    pub fn take_look(&mut self) -> Option<String> {
        self.looks.to_keep.take()
    }

    /// Whether the player may choose how it looks here.
    pub fn offers_look(&self) -> bool {
        self.player
            .is_some_and(|player| self.runtime.wears_choice(player))
    }

    /// Whether the player is choosing.
    pub fn is_choosing_look(&self) -> bool {
        self.looks.panel.is_some()
    }

    /// Shows the panel to choose in, if the game offers a choice.
    pub fn choose_look(&mut self) {
        self.looks.was_shown = false;
    }

    /// Tells the server, before anything else, what the player chose in an earlier play.
    pub(crate) fn tell_look(&mut self) {
        if self.player.is_some() && !self.looks.has_told {
            self.looks.has_told = true;
            let kept = self.looks.kept.clone();
            self.runtime.tell_look(kept.unwrap_or_default());
        }
    }

    /// One frame of the panel.
    pub(crate) fn look(&mut self) {
        let Some(player) = self.player else {
            return;
        };
        if self.looks.panel.is_none() && self.looks.was_shown {
            return;
        }
        let offer = self.runtime.look_offer();
        let offer = offer.filter(|_| self.runtime.wears_choice(player));
        let camera = self.runtime.camera();
        let mut model = self.runtime.model().borrow_mut();
        let looks = &mut self.looks;
        let Some(offer) = offer else {
            if let Some(panel) = looks.panel.take() {
                panel.close(&mut model);
            }
            return;
        };
        if !looks.is_read {
            looks.is_read = true;
            let kept = looks.kept.as_deref().unwrap_or_default();
            looks.choice = Choice::read(kept, &offer);
        }
        if looks.panel.is_none() {
            // Before the first character there is nothing to see it on.
            if !has_character(&model, player) {
                return;
            }
            looks.was_shown = true;
            looks.panel = Panel::open(&mut model, &offer);
        }
        let Some(panel) = &mut looks.panel else {
            return;
        };
        let size = camera.and_then(|camera| model.read(camera.instance).pair("ViewportSize"));
        let size = size.unwrap_or([1280.0, 720.0]);
        let did = panel.frame(&mut model, player, &offer, &mut looks.choice, size);
        let text = looks.choice.write();
        if did == Some(Did::Finished) {
            looks.to_keep = Some(text.clone());
            looks.kept = Some(text);
            if let Some(panel) = looks.panel.take() {
                panel.close(&mut model);
            }
        } else if did == Some(Did::Changed) {
            drop(model);
            self.runtime.tell_look(text);
        }
    }
}

fn has_character(model: &DataModel, player: InstanceId) -> bool {
    let character = model.read(player).instance("Character");
    character.is_some_and(|character| model.contains(character))
}
