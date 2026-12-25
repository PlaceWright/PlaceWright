//! The players of a runtime: joining, how they look, what they ask of the server, and
//! leaving.

use placewright_core::{InstanceId, Value};

use crate::runtime::{Runtime, Shared};

impl Runtime {
    /// The player this `DataModel` is played by joins: a `Player` under `Players`,
    /// which becomes `Players.LocalPlayer`, with its `PlayerGui`, `PlayerScripts` and
    /// `Backpack`. `PlayerAdded` fires and a resumption point follows; then the
    /// character spawns, if `Players.CharacterAutoLoads` is true, and another
    /// resumption point follows. So scripts that listen have run when this returns. From then on each [`step`](Self::step)
    /// respawns the character after it dies.
    ///
    /// The host calls it once the place's own scripts have started and before any
    /// client script runs. A runtime that is given no player has none.
    pub fn add_local_player(
        &self,
        user: &placewright_players::User,
    ) -> Result<InstanceId, placewright_players::Error> {
        self.join(user, true, |_, _| {})
    }

    /// A player joins a game server: as [`add_local_player`](Self::add_local_player),
    /// but `Players.LocalPlayer` is left alone, because a server has none. The
    /// player's own client is told which `Player` is its own.
    pub fn add_player(
        &self,
        user: &placewright_players::User,
    ) -> Result<InstanceId, placewright_players::Error> {
        self.join(user, false, |_, _| {})
    }

    /// `known` is called with the player before anybody hears of it.
    pub(crate) fn join(
        &self,
        user: &placewright_players::User,
        local: bool,
        known: impl FnOnce(&Shared, InstanceId),
    ) -> Result<InstanceId, placewright_players::Error> {
        let player = {
            let mut server = self.shared.players.borrow_mut();
            server.add_player(&mut self.shared.model.borrow_mut(), user, local)
        };
        if let Ok(player) = player {
            known(&self.shared, player);
            // The whole place goes to its client at once.
            crate::world::persistent_loaded(&self.shared, player);
        }
        // The listeners of `PlayerAdded` run before the character is loaded.
        self.resumption_point();
        let player = player?;
        let loaded = {
            let mut server = self.shared.players.borrow_mut();
            server.load_first_character(&mut self.shared.model.borrow_mut(), player)
        };
        crate::characters::looks::warn(&self.shared);
        self.resumption_point();
        loaded.map(|_| player)
    }

    /// Says how a user chose to look, before the user joins or while its player is here:
    /// each property of a `HumanoidDescription` that is not as usual, by name. Every
    /// character the user is given from then on looks so, until the user leaves.
    pub fn set_appearance(
        &self,
        user: i64,
        look: &[(String, Value)],
    ) -> Result<(), placewright_players::Error> {
        let mut server = self.shared.players.borrow_mut();
        server.set_look(&mut self.shared.model.borrow_mut(), user, look)
    }

    /// Gives the model that one of the game's own asset ids stands for: an instance out
    /// of the tree. A `HumanoidDescription` that names the id is dressed from it.
    pub fn add_model(&self, id: i64, template: InstanceId) {
        self.shared.players.borrow_mut().add_asset(id, template);
    }

    /// A player leaves: `PlayerRemoving` fires with the player and why, its character
    /// and its `Player` are destroyed, a script that waits for its client's answer gets
    /// an error, and a resumption point follows.
    pub fn remove_player(&self, player: InstanceId, reason: crate::ExitReason) {
        crate::remote::session::remove_player(&self.shared, player, reason);
        self.resumption_point();
    }

    /// Says this runtime's tree is a copy of a game server's, as a client holds it.
    /// The server decides who joins, when a character is loaded and when one that
    /// fell off the world loses its parts; here `Player:LoadCharacter` raises an
    /// error, and health is only watched, so `HealthChanged` and `Died` still fire.
    /// The host says so at startup, before the first step.
    pub fn follow_server(&self) {
        self.shared.players.borrow_mut().follow();
    }

    /// Does what a player's client asks for its character, if it may.
    pub fn answer(&self, player: InstanceId, request: placewright_players::Request) {
        let mut server = self.shared.players.borrow_mut();
        server.answer(&mut self.shared.model.borrow_mut(), player, request);
    }

    /// On a side that follows a server: what the local player asked of that server since
    /// this was last called.
    pub fn take_requests(&self) -> Vec<placewright_players::Request> {
        self.shared.players.borrow_mut().take_requests()
    }

    /// What players may choose to look like in this game, if they choose: what the pack's
    /// details say, once they have come.
    pub fn look_offer(&self) -> Option<placewright_players::appearance::choice::Offer> {
        self.shared.players.borrow().offer().cloned()
    }

    /// Whether what the player chooses is what its characters show.
    pub fn wears_choice(&self, player: InstanceId) -> bool {
        let model = self.shared.model.borrow();
        self.shared.players.borrow().wears_choice(&model, player)
    }

    /// On a side that follows a server: tells it what the local player chose to look
    /// like, as a [`Choice`](placewright_players::appearance::choice::Choice) is written,
    /// or nothing if it has not chosen yet.
    pub fn tell_look(&self, text: String) {
        self.shared.players.borrow_mut().tell_choice(text);
    }

    /// Gives the server of the players the host's random numbers, which choose among
    /// several spawn locations. Without them the choices follow a fixed sequence.
    pub fn set_spawn_random(&self, random: impl FnMut() -> u32 + 'static) {
        self.shared.players.borrow_mut().set_random(random);
    }
}
