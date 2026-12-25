//! The players of one place: joining, loading a character, and respawning.

mod acts;
mod choosing;
mod looks;

use std::cell::Cell;
use std::collections::BTreeSet;
use std::fmt;

use placewright_core::humanoid::CLASS as HUMANOID;
use placewright_core::world::PartWorld;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_rig::Rig;

use crate::appearance::{self, Appearance};
use crate::health::Health;
use crate::request::Request;
use crate::seats::Seats;
use crate::spawn;
use crate::teams::{self, Teams};
use crate::tools::Tools;
use crate::touch::Touchers;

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

/// How long a message takes to a player and back, in seconds, attached to its `Player`
/// by a host that measures it.
#[derive(Debug, Default)]
pub struct Ping(pub Cell<f64>);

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
    /// What its client says of the look it chose.
    choosing: choosing::Choosing,
}

/// The server's side of every player of one `DataModel`.
pub struct Server {
    /// The default rig, parsed when the first character is made.
    rig: Option<Rig>,
    players: Vec<Entry>,
    health: Health,
    seats: Seats,
    tools: Tools,
    teams: Teams,
    looks: Appearance,
    /// On a side that follows: what the local player asks of the server, the pedals it
    /// last told, and the `Humanoid` it last said is dead.
    asked: Vec<Request>,
    pedals: [f32; 2],
    died: Option<InstanceId>,
    /// Each spawn `ForceField` and when it goes.
    fields: Vec<(InstanceId, f64)>,
    /// What went wrong that the developer should hear of.
    warnings: Vec<String>,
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

/// The player's character, if it has one that still exists.
fn character_of(model: &DataModel, player: InstanceId) -> Option<InstanceId> {
    let character = model.read(player).instance("Character");
    character.filter(|character| model.contains(*character))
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
            seats: Seats::default(),
            tools: Tools::default(),
            teams: Teams::default(),
            looks: Appearance::default(),
            asked: Vec::new(),
            pedals: [0.0; 2],
            died: None,
            fields: Vec::new(),
            warnings: Vec::new(),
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

    /// Gives the mouse that `Tool.Equipped` hands to the scripts of whoever plays here.
    pub fn set_mouse(&mut self, mouse: InstanceId) {
        self.tools.mouse = Some(mouse);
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
            ("CharacterAppearanceId", Value::Int(user.user_id)),
            ("Neutral", Value::Bool(true)),
        ];
        for (name, value) in set {
            model.set_unchecked(player, name, value).map_err(tree)?;
        }
        for class in ["PlayerGui", "PlayerScripts", "Backpack", "StarterGear"] {
            let container = model.create_unchecked(class).map_err(tree)?;
            model.set_parent(container, Some(player)).map_err(tree)?;
        }
        model.set_parent(player, Some(players)).map_err(tree)?;
        if local {
            let local_player = Value::Instance(Some(player));
            model
                .set_unchecked(players, "LocalPlayer", local_player)
                .map_err(tree)?;
        }
        teams::auto_assign(model, player);
        self.teams.refresh(model, false);
        self.players.push(Entry {
            player,
            respawn_at: None,
            choosing: choosing::Choosing::new(self.time),
        });
        model.fire_named(players, "PlayerAdded", &[Value::Instance(Some(player))]);
        Ok(player)
    }

    /// Loads the character of a player who has just joined, if
    /// `Players.CharacterAutoLoads` is true and nothing has given it one already. One
    /// whose look names models that are still to come is loaded by the
    /// [`step`](Self::step) after they have.
    pub fn load_first_character(
        &mut self,
        model: &mut DataModel,
        player: InstanceId,
    ) -> Result<Option<InstanceId>, Error> {
        let auto = model
            .service("Players")
            .is_none_or(|players| model.read(players).flag("CharacterAutoLoads", true));
        if !auto || character_of(model, player).is_some() {
            return Ok(None);
        }
        if !self.is_ready(model, player) {
            // It spawns in the step that finds its look here.
            if let Some(entry) = self.players.iter_mut().find(|e| e.player == player) {
                entry.respawn_at = Some(self.time);
            }
            return Ok(None);
        }
        self.load_character(model, player).map(Some)
    }

    /// A player is about to leave: `PlayerRemoving` fires with the player and `reason`,
    /// an item of `PlayerExitReason`. The host lets its listeners run, which still find
    /// all there is under the `Player`, and then calls
    /// [`remove_player`](Self::remove_player).
    pub fn player_leaving(&self, model: &mut DataModel, player: InstanceId, reason: Value) {
        if !self.players.iter().any(|entry| entry.player == player) {
            return;
        }
        if let Some(players) = model.service("Players") {
            let leaving = Value::Instance(Some(player));
            model.fire_named(players, "PlayerRemoving", &[leaving, reason]);
        }
    }

    /// A player has left: its character and its `Player` are destroyed.
    pub fn remove_player(&mut self, model: &mut DataModel, player: InstanceId) {
        let Some(index) = self.players.iter().position(|e| e.player == player) else {
            return;
        };
        self.players.remove(index);
        if let Some(players) = model.service("Players") {
            if model.get(players, "LocalPlayer") == Ok(Value::Instance(Some(player))) {
                let _ = model.set_unchecked(players, "LocalPlayer", Value::Instance(None));
            }
        }
        remove_character(model, player);
        let user = model.read(player).whole("UserId", 0);
        self.looks.forget(model, user);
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
        self.load_character_as(model, player, None)
    }

    /// `Player:LoadCharacterWithHumanoidDescription`: as
    /// [`load_character`](Self::load_character), and the character looks as the
    /// description says. With none given it looks as the place's
    /// `StarterHumanoidDescription` says, or as the player
    /// [chose](Self::set_appearance), and as our own rig does if neither is there. A
    /// place's own `StarterCharacter` is dressed only when a description is given.
    pub fn load_character_as(
        &mut self,
        model: &mut DataModel,
        player: InstanceId,
        description: Option<InstanceId>,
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
        let is_own = description.is_none();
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

        let description = description.or_else(|| self.look_of(model, player));
        let rig = own_rig(&mut self.rig)?;
        let point = spawn::choose(model, player, &mut *self.random);
        let character = spawn::build(model, rig, player, &point).map_err(tree)?;
        if let Ok(Some(field)) = model.find_first_child_of_class(character, "ForceField") {
            self.fields.push((field, self.time + point.protection));
        }
        fill_backpack(model, player).map_err(tree)?;
        if let Some(description) = description {
            if let Some(humanoid) = appearance::humanoid_of(model, character) {
                let dressed = self.looks.dress(model, humanoid, description, false);
                self.warnings.extend(dressed.map_err(tree)?);
            }
        }
        self.dressed_as_chosen(model, player, is_own.then_some(character));

        // The signals run once `Character` is set, and `CharacterAdded` is told before
        // the change of the property.
        let value = Value::Instance(Some(character));
        model.fire_named(player, "CharacterAdded", std::slice::from_ref(&value));
        model
            .set(player, "Character", value.clone())
            .map_err(tree)?;
        model.fire_named(player, "CharacterAppearanceLoaded", &[value]);
        Ok(character)
    }

    /// One step of the server's own work, `dt` seconds long. The host runs it after
    /// the simulation has moved the characters:
    ///
    /// 1. A spawn `ForceField` whose time is up is destroyed.
    /// 2. Health: every `Humanoid`'s `Health` is held in range, and one with none
    ///    left, or whose character fell below `Workspace.FallenPartsDestroyHeight` or
    ///    lost its neck, dies. A player's character heals by a hundredth each second,
    ///    unless it holds a script named `Health`.
    /// 3. A player whose character died is given `Players.RespawnTime` seconds, if
    ///    `Players.CharacterAutoLoads` is true.
    /// 4. A player whose time is up gets a new character, as `LoadCharacter` does.
    /// 5. Teams, tools and seats: who changed teams, by script or by a spawn location;
    ///    what each character holds, and what it picks up; who sits down and gets up.
    ///
    /// `world` is what simulates the parts of the tree, if anything does: it says what
    /// a limb touches by their true shapes, and not by their boxes.
    pub fn step(&mut self, model: &mut DataModel, dt: f64, world: Option<&dyn PartWorld>) {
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

        let heals = if self.follows() {
            BTreeSet::new()
        } else {
            self.healing(model)
        };
        let step = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        self.health.step(model, &heals, step);

        let players = model.service("Players");
        let auto =
            players.is_none_or(|players| model.read(players).flag("CharacterAutoLoads", true));
        let respawn_time = players.map_or(5.0, |players| {
            model.read(players).wide_number("RespawnTime", 5.0).max(0.0)
        });
        if !self.follows() {
            self.take_choices(model);
        }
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
            if !self.is_ready(model, player) {
                if let Some(entry) = self.players.iter_mut().find(|e| e.player == player) {
                    entry.respawn_at = Some(now);
                }
                continue;
            }
            // Fails for a player who has left, who needs no character.
            let _ = self.load_character(model, player);
        }

        let follows = self.follows();
        self.tools.now = now;
        if !follows {
            let touchers = Touchers::new(world);
            teams::touch_spawns(model, &touchers);
            self.tools.pick_up(model, &touchers);
            self.seats.step(model, now, &touchers);
            self.looks.step(model);
        }
        self.teams.refresh(model, follows);
        self.tools.step(model, follows);
        if follows {
            self.watch_own(model);
        }
    }

    /// Notes for the server what this side did to its own character that is the
    /// server's to do: how it drives, and that it died here.
    fn watch_own(&mut self, model: &DataModel) {
        let player = model.service("Players");
        let player = player.and_then(|players| model.read(players).instance("LocalPlayer"));
        let character = player.and_then(|player| character_of(model, player));
        let humanoid = character.and_then(|c| model.find_first_child_of_class(c, HUMANOID).ok()?);
        let Some(humanoid) = humanoid else {
            return;
        };
        let seat = placewright_core::humanoid::seat_of(model, humanoid);
        let pedals = seat
            .filter(|seat| model.is_a(*seat, "VehicleSeat") == Ok(true))
            .map_or([0.0; 2], |seat| {
                ["ThrottleFloat", "SteerFloat"].map(|name| model.read(seat).number(name, 0.0))
            });
        if pedals != self.pedals {
            self.pedals = pedals;
            self.asked.push(Request::Drive(pedals));
        }
        if self.health.is_dead(humanoid) && self.died != Some(humanoid) {
            self.died = Some(humanoid);
            self.asked.push(Request::Die);
        }
    }

    /// What a script should be warned of since this was last called.
    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }

    /// What the local player asked of the server since this was last called. Nothing on
    /// a side that decides for itself.
    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.asked)
    }

    /// The `Humanoid`s of the players' characters that heal by themselves: those with no
    /// script named `Health`, which does it instead.
    fn healing(&self, model: &DataModel) -> BTreeSet<InstanceId> {
        let characters = self.players.iter();
        let characters = characters.filter_map(|entry| character_of(model, entry.player));
        characters
            .filter(|character| {
                let script = model.find_first_child(*character, "Health");
                !matches!(script, Ok(Some(script)) if model.is_a(script, "BaseScript") == Ok(true))
            })
            .filter_map(|character| model.find_first_child_of_class(character, HUMANOID).ok()?)
            .collect()
    }
}

/// The default rig, read when it is first needed.
fn own_rig(kept: &mut Option<Rig>) -> Result<&Rig, Error> {
    if kept.is_none() {
        let rig = placewright_rig::bundled::default_rig();
        *kept = Some(rig.map_err(|error| Error(error.to_string()))?);
    }
    let missing = || Error("there is no default rig".to_owned());
    kept.as_ref().ok_or_else(missing)
}

/// Fires `CharacterRemoving` and destroys the player's character, if it has one.
fn remove_character(model: &mut DataModel, player: InstanceId) {
    let Some(old) = character_of(model, player) else {
        return;
    };
    model.fire_named(player, "CharacterRemoving", &[Value::Instance(Some(old))]);
    let _ = model.destroy(old);
}

/// Puts a copy of each thing in `StarterPack`, and of each in the player's
/// `StarterGear`, into its `Backpack`. `StarterGui` is the client's to copy, and the
/// starter scripts are `placewright_starter`'s.
fn fill_backpack(model: &mut DataModel, player: InstanceId) -> Result<(), placewright_core::Error> {
    let Some(pack) = model.find_first_child_of_class(player, "Backpack")? else {
        return Ok(());
    };
    let gear = model.find_first_child_of_class(player, "StarterGear")?;
    for from in [model.service("StarterPack"), gear].into_iter().flatten() {
        for item in model.children(from)? {
            let copy = model.clone_tree(item)?;
            model.set_parent(copy, Some(pack))?;
        }
    }
    Ok(())
}
