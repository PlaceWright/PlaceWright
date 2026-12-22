//! The players of one place: joining, loading a character, and respawning.

use std::fmt;

use placewright_core::humanoid::CLASS as HUMANOID;
use placewright_core::{DataModel, InstanceId, Signal, Value};
use placewright_rig::Rig;

use crate::health::Health;
use crate::spawn;

/// Slack when a time is compared with a deadline, in seconds: steps of a sixtieth do
/// not add up to whole seconds exactly.
const TIME_SLACK: f64 = 1e-6;

/// Who a player is, as the host knows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct User {
    /// `Player.Name`, which is also the character's name.
    pub name: String,
    /// `Player.DisplayName`.
    pub display_name: String,
    /// `Player.UserId`.
    pub user_id: i64,
}

impl Default for User {
    /// The one user of a place played alone: `Player`, with the id 1.
    fn default() -> Self {
        User {
            name: "Player".to_owned(),
            display_name: "Player".to_owned(),
            user_id: 1,
        }
    }
}

/// A player could not be added or a character could not be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

fn tree(error: placewright_core::Error) -> Error {
    Error(error.to_string())
}

/// One player the server looks after.
#[derive(Debug)]
struct Entry {
    player: InstanceId,
    /// When the player's dead character is replaced, in the server's own time.
    respawn_at: Option<f64>,
}

/// The server's side of every player of one `DataModel`.
pub struct Server {
    /// The default rig, parsed when the first character is made.
    rig: Option<Rig>,
    players: Vec<Entry>,
    health: Health,
    /// Each spawn `ForceField` and when it goes.
    fields: Vec<(InstanceId, f64)>,
    /// Seconds stepped so far.
    time: f64,
    random: Box<dyn FnMut() -> u32>,
}

impl fmt::Debug for Server {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Server")
            .field("players", &self.players)
            .field("time", &self.time)
            .finish_non_exhaustive()
    }
}

impl Default for Server {
    fn default() -> Self {
        Self::new()
    }
}

fn fire(model: &mut DataModel, id: InstanceId, signal: &str, args: &[Value]) {
    // Fails only for an instance that is gone, which has nobody listening.
    let _ = model.fire(id, &Signal::named(signal), args);
}

fn flag(model: &DataModel, id: InstanceId, name: &str, default: bool) -> bool {
    match model.get(id, name) {
        Ok(Value::Bool(flag)) => flag,
        _ => default,
    }
}

/// The player's character, if it has one that still exists.
fn character_of(model: &DataModel, player: InstanceId) -> Option<InstanceId> {
    match model.get(player, "Character") {
        Ok(Value::Instance(Some(character))) if model.contains(character) => Some(character),
        _ => None,
    }
}

impl Server {
    /// A server with no players. Until [`set_random`](Self::set_random) is called its
    /// choices among several spawn locations follow a fixed sequence, so a run is
    /// repeatable.
    pub fn new() -> Self {
        // A xorshift generator from a fixed seed.
        let mut state: u32 = 0x9E37_79B9;
        Server {
            rig: None,
            players: Vec::new(),
            health: Health::default(),
            fields: Vec::new(),
            time: 0.0,
            random: Box::new(move || {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state
            }),
        }
    }

    /// Gives the server the host's random numbers. They choose among several spawn
    /// locations; nothing here reads a clock or the machine's own randomness.
    pub fn set_random(&mut self, random: impl FnMut() -> u32 + 'static) {
        self.random = Box::new(random);
    }

    /// Says the tree is a copy of a game server's, which a client holds: the server
    /// decides who joins, when a character is loaded and when one that fell off the
    /// world loses its parts, and this side only follows. Health is still watched
    /// here, so `HealthChanged` and `Died` fire on the copy too.
    pub fn follow(&mut self) {
        self.health.follows = true;
    }

    /// Whether [`follow`](Self::follow) was called.
    pub fn follows(&self) -> bool {
        self.health.follows
    }

    /// The `Player` instances, in the order they joined.
    pub fn players(&self) -> Vec<InstanceId> {
        self.players.iter().map(|entry| entry.player).collect()
    }

    /// A player joins: a `Player` under `Players` with an empty `PlayerGui`,
    /// `PlayerScripts` and `Backpack`, and `PlayerAdded` fires. The player has no
    /// character yet: the host lets the listeners of `PlayerAdded` run and then calls
    /// [`load_first_character`](Self::load_first_character), so a script that connects
    /// to `CharacterAdded` when the player joins hears of the first character.
    ///
    /// `local` says the player is the one this `DataModel` is played by: it becomes
    /// `Players.LocalPlayer`, before `PlayerAdded` fires.
    pub fn add_player(
        &mut self,
        model: &mut DataModel,
        user: &User,
        local: bool,
    ) -> Result<InstanceId, Error> {
        let players = model.create_service("Players").map_err(tree)?;
        let player = model.create_unchecked("Player").map_err(tree)?;
        let set = [
            ("Name", Value::string(user.name.as_str())),
            ("DisplayName", Value::string(user.display_name.as_str())),
            ("UserId", Value::Int(user.user_id)),
            ("Neutral", Value::Bool(true)),
        ];
        for (name, value) in set {
            model.set_unchecked(player, name, value).map_err(tree)?;
        }
        for class in ["PlayerGui", "PlayerScripts", "Backpack"] {
            let container = model.create_unchecked(class).map_err(tree)?;
            model.set_parent(container, Some(player)).map_err(tree)?;
        }
        fill_player(model, player);
        model.set_parent(player, Some(players)).map_err(tree)?;
        if local {
            let local_player = Value::Instance(Some(player));
            model
                .set_unchecked(players, "LocalPlayer", local_player)
                .map_err(tree)?;
        }
        self.players.push(Entry {
            player,
            respawn_at: None,
        });
        fire(
            model,
            players,
            "PlayerAdded",
            &[Value::Instance(Some(player))],
        );
        Ok(player)
    }

    /// Loads the character of a player who has just joined, if
    /// `Players.CharacterAutoLoads` is true and nothing has given it one already.
    pub fn load_first_character(
        &mut self,
        model: &mut DataModel,
        player: InstanceId,
    ) -> Result<Option<InstanceId>, Error> {
        let auto = model
            .service("Players")
            .is_none_or(|players| flag(model, players, "CharacterAutoLoads", true));
        if !auto || character_of(model, player).is_some() {
            return Ok(None);
        }
        self.load_character(model, player).map(Some)
    }

    /// A player leaves: `PlayerRemoving` fires, then the character and the `Player`
    /// are destroyed.
    pub fn remove_player(&mut self, model: &mut DataModel, player: InstanceId) {
        let Some(index) = self.players.iter().position(|e| e.player == player) else {
            return;
        };
        self.players.remove(index);
        if let Some(players) = model.service("Players") {
            fire(
                model,
                players,
                "PlayerRemoving",
                &[Value::Instance(Some(player))],
            );
            if model.get(players, "LocalPlayer") == Ok(Value::Instance(Some(player))) {
                let _ = model.set_unchecked(players, "LocalPlayer", Value::Instance(None));
            }
        }
        remove_character(model, player);
        let _ = model.destroy(player);
    }

    /// `Player:LoadCharacter`: removes the player's character, if it has one, and
    /// spawns a new one at once. In order:
    ///
    /// 1. `CharacterRemoving(old)` fires and the old character is destroyed.
    /// 2. The `Backpack` and the `PlayerGui` are emptied, but for interfaces whose
    ///    `ResetOnSpawn` is off.
    /// 3. A spawn location is chosen and the new character is built on it, under
    ///    `Workspace`.
    /// 4. `Player.Character` is set, and `CharacterAdded(new)` and then
    ///    `CharacterAppearanceLoaded(new)` fire.
    pub fn load_character(
        &mut self,
        model: &mut DataModel,
        player: InstanceId,
    ) -> Result<InstanceId, Error> {
        if self.follows() {
            return Err(Error(
                "a character can only be loaded by the game server".to_owned(),
            ));
        }
        if !model.contains(player) || model.is_destroyed(player) == Ok(true) {
            return Err(Error("the player has left".to_owned()));
        }
        if let Some(entry) = self.players.iter_mut().find(|e| e.player == player) {
            entry.respawn_at = None;
        }
        remove_character(model, player);
        for class in ["Backpack", "PlayerGui"] {
            if let Ok(Some(container)) = model.find_first_child_of_class(player, class) {
                for child in model.children(container).unwrap_or_default() {
                    // An interface that is not reset on a spawn stays.
                    if model.get(child, "ResetOnSpawn") != Ok(Value::Bool(false)) {
                        let _ = model.destroy(child);
                    }
                }
            }
        }

        if self.rig.is_none() {
            let rig = placewright_rig::bundled::default_rig();
            self.rig = Some(rig.map_err(|error| Error(error.to_string()))?);
        }
        let Some(rig) = &self.rig else {
            return Err(Error("there is no default rig".to_owned()));
        };
        let point = spawn::choose(model, player, &mut *self.random);
        let character = spawn::build(model, rig, player, &point).map_err(tree)?;
        if let Ok(Some(field)) = model.find_first_child_of_class(character, "ForceField") {
            self.fields.push((field, self.time + point.protection));
        }
        fill_character(model, player, character);

        let value = Value::Instance(Some(character));
        model
            .set(player, "Character", value.clone())
            .map_err(tree)?;
        fire(
            model,
            player,
            "CharacterAdded",
            std::slice::from_ref(&value),
        );
        fire(model, player, "CharacterAppearanceLoaded", &[value]);
        Ok(character)
    }

    /// One step of the server's own work, `dt` seconds long. The host runs it after
    /// the simulation has moved the characters:
    ///
    /// 1. A spawn `ForceField` whose time is up is destroyed.
    /// 2. Health: every `Humanoid`'s `Health` is held in range, and one with none
    ///    left, or whose character fell below `Workspace.FallenPartsDestroyHeight`,
    ///    dies.
    /// 3. A player whose character died is given `Players.RespawnTime` seconds, if
    ///    `Players.CharacterAutoLoads` is true.
    /// 4. A player whose time is up gets a new character, as `LoadCharacter` does.
    pub fn step(&mut self, model: &mut DataModel, dt: f64) {
        if dt.is_finite() && dt > 0.0 {
            self.time += dt;
        }
        let now = self.time;
        self.fields.retain(|(field, until)| {
            let keep = *until > now + TIME_SLACK;
            if !keep {
                let _ = model.destroy(*field);
            }
            keep
        });

        self.health.step(model);

        let players = model.service("Players");
        let auto = players.is_none_or(|players| flag(model, players, "CharacterAutoLoads", true));
        let respawn_time = players
            .and_then(|players| match model.get(players, "RespawnTime") {
                Ok(Value::Number(seconds)) if seconds.is_finite() => Some(seconds.max(0.0)),
                _ => None,
            })
            .unwrap_or(5.0);
        let mut due = Vec::new();
        for entry in &mut self.players {
            if entry.respawn_at.is_none() && auto {
                let died = character_of(model, entry.player)
                    .and_then(|c| model.find_first_child_of_class(c, HUMANOID).ok()?)
                    .is_some_and(|humanoid| self.health.is_dead(humanoid));
                if died {
                    entry.respawn_at = Some(now + respawn_time);
                }
            }
            if entry.respawn_at.is_some_and(|at| at <= now + TIME_SLACK) {
                entry.respawn_at = None;
                due.push(entry.player);
            }
        }
        for player in due {
            // Fails for a player who has left, who needs no character.
            let _ = self.load_character(model, player);
        }
    }
}

/// Fires `CharacterRemoving` and destroys the player's character, if it has one.
fn remove_character(model: &mut DataModel, player: InstanceId) {
    let Some(old) = character_of(model, player) else {
        return;
    };
    fire(
        model,
        player,
        "CharacterRemoving",
        &[Value::Instance(Some(old))],
    );
    let _ = model.destroy(old);
}

/// Where a joining player's containers are filled: `StarterPlayerScripts` into the
/// `PlayerScripts`. Nothing is copied yet.
fn fill_player(_model: &mut DataModel, _player: InstanceId) {}

/// Where a new character and its player's containers are filled:
/// `StarterCharacterScripts` into the character and `StarterPack` into the `Backpack`.
/// Nothing is copied yet. `StarterGui` is the client's to copy.
fn fill_character(_model: &mut DataModel, _player: InstanceId, _character: InstanceId) {}
