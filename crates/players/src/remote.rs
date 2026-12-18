//! Players as a client sees them: in a copy of the game server's tree.
//!
//! The server makes each `Player` and each character, and the copy only receives
//! them. The signals a script waits on are not part of the tree, so whoever applies
//! what arrived calls these, and the same signals fire on the copy.

use placewright_core::{DataModel, InstanceId, Signal, Value};

const PLAYERS: &str = "Players";
const PLAYER: &str = "Player";

fn fire(model: &mut DataModel, id: InstanceId, signal: &str, args: &[Value]) {
    // Fails only for an instance that is gone, which has nobody listening.
    let _ = model.fire(id, &Signal::named(signal), args);
}

fn is_player(model: &DataModel, id: InstanceId) -> bool {
    model.class_name(id).ok().as_deref() == Some(PLAYER)
}

/// Makes a `Player` of the copy its local player: `Players.LocalPlayer`.
pub fn set_local_player(
    model: &mut DataModel,
    player: InstanceId,
) -> Result<(), placewright_core::Error> {
    let players = model.create_service(PLAYERS)?;
    model.set_unchecked(players, "LocalPlayer", Value::Instance(Some(player)))
}

/// An instance arrived under a parent. A `Player` under `Players` fires
/// `PlayerAdded(player)`.
pub fn parented(model: &mut DataModel, id: InstanceId, parent: InstanceId) {
    if is_player(model, id) && Some(parent) == model.service(PLAYERS) {
        fire(model, parent, "PlayerAdded", &[Value::Instance(Some(id))]);
    }
}

/// A property arrived; `old` is what it read before. A `Player` whose `Character`
/// changed fires `CharacterRemoving(old)` if it had one, and for a new one
/// `CharacterAdded(new)` and then `CharacterAppearanceLoaded(new)`.
pub fn property_set(model: &mut DataModel, id: InstanceId, property: &str, old: &Value) {
    if property != "Character" || !is_player(model, id) {
        return;
    }
    let new = model.get(id, property).unwrap_or(Value::Nil);
    if new == *old {
        return;
    }
    if let Value::Instance(Some(old)) = old {
        if model.contains(*old) {
            fire(
                model,
                id,
                "CharacterRemoving",
                &[Value::Instance(Some(*old))],
            );
        }
    }
    if let Value::Instance(Some(_)) = new {
        fire(model, id, "CharacterAdded", std::slice::from_ref(&new));
        fire(model, id, "CharacterAppearanceLoaded", &[new]);
    }
}

/// An instance is about to be removed. A `Player` under `Players` fires
/// `PlayerRemoving(player)`.
pub fn removing(model: &mut DataModel, id: InstanceId) {
    let players = model.service(PLAYERS);
    if is_player(model, id) && players.is_some() && model.parent(id) == Ok(players) {
        if let Some(players) = players {
            fire(
                model,
                players,
                "PlayerRemoving",
                &[Value::Instance(Some(id))],
            );
        }
    }
}
