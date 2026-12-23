//! Client scripts: the scripts that run for the local player.
//!
//! A runtime has a local player only if the host says so at startup, with
//! [`Runtime::start_client_scripts`](crate::Runtime::start_client_scripts). Nothing
//! else here asks which side it is on: a runtime with no local player simply never
//! starts a client script.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use mlua::Lua;
use placewright_core::{DataModel, InstanceId, Listener, Signal, Value};

use crate::instance::{source_of, stored};
use crate::runtime::Shared;

/// The children of a player whose scripts run for that player.
const PLAYER_CONTAINERS: [&str; 3] = ["PlayerScripts", "PlayerGui", "Backpack"];
/// The number of `RunContext.Client`.
const RUN_CONTEXT_CLIENT: u32 = 2;

/// The local player and the client scripts already started for it.
#[derive(Default)]
pub(crate) struct ClientState {
    player: Cell<Option<InstanceId>>,
    /// Whether scripts that arrive are looked at.
    listening: Cell<bool>,
    started: RefCell<HashSet<InstanceId>>,
}

/// Whether the instance is a script meant for a client, and enabled: a `LocalScript`,
/// or a `Script` whose `RunContext` is Client.
fn is_client_script(model: &DataModel, id: InstanceId) -> bool {
    let for_client = match model.class_name(id).ok().as_deref() {
        Some("LocalScript") => true,
        Some("Script") => matches!(
            stored(model, id, "RunContext"),
            Some(Value::Enum(item)) if item.value == RUN_CONTEXT_CLIENT
        ),
        _ => false,
    };
    for_client
        && stored(model, id, "Disabled") != Some(Value::Bool(true))
        && stored(model, id, "Enabled") != Some(Value::Bool(false))
}

fn character_of(model: &DataModel, player: InstanceId) -> Option<InstanceId> {
    model.read(player).instance("Character")
}

/// Whether the instance is somewhere a client script runs for this player: in the
/// player's `PlayerScripts`, `PlayerGui` or `Backpack`, in its character, or in
/// `ReplicatedFirst`.
fn in_client_container(model: &DataModel, id: InstanceId, player: InstanceId) -> bool {
    let character = character_of(model, player);
    let replicated_first = model.service("ReplicatedFirst");
    let mut at = model.parent(id).ok().flatten();
    while let Some(ancestor) = at {
        if Some(ancestor) == character || Some(ancestor) == replicated_first {
            return true;
        }
        let parent = model.parent(ancestor).ok().flatten();
        if parent == Some(player) {
            let class = model.class_name(ancestor).ok();
            return PLAYER_CONTAINERS.contains(&class.as_deref().unwrap_or_default());
        }
        at = parent;
    }
    false
}

/// Starts the instance if it is a client script in a client container that has not
/// been started. Returns whether it was.
fn consider(shared: &Shared, lua: &Lua, id: InstanceId) -> bool {
    let Some(player) = shared.client.player.get() else {
        return false;
    };
    let (name, source) = {
        let model = shared.model.borrow();
        if !model.contains(id)
            || !is_client_script(&model, id)
            || !in_client_container(&model, id, player)
        {
            return false;
        }
        (
            model.full_name(id).unwrap_or_default(),
            source_of(&model, id),
        )
    };
    if !shared.client.started.borrow_mut().insert(id) {
        return false;
    }
    shared.start(lua, &name, &source, Some(id));
    true
}

/// Starts every client script under `root` that is due. Returns how many.
fn scan(shared: &Shared, lua: &Lua, root: InstanceId) -> usize {
    let found = shared.model.borrow().descendants(root).unwrap_or_default();
    found
        .into_iter()
        .filter(|&id| consider(shared, lua, id))
        .count()
}

/// A listener that runs `action` with the runtime and the event's first argument, if
/// that is an instance.
fn listener(shared: &Rc<Shared>, action: fn(&Shared, &Lua, InstanceId)) -> Listener {
    let weak = Rc::downgrade(shared);
    Rc::new(move |args: &[Value]| {
        let Some(shared) = weak.upgrade() else {
            return;
        };
        let Some(lua) = shared.lua.try_upgrade() else {
            return;
        };
        if let Some(Value::Instance(Some(id))) = args.first() {
            action(&shared, &lua, *id);
        }
    })
}

/// Makes `player` the local player and starts the client scripts of `ReplicatedFirst`,
/// which run before the game counts as loaded. Returns how many.
pub(crate) fn start_first(shared: &Shared, lua: &Lua, player: InstanceId) -> usize {
    shared.client.player.set(Some(player));
    let first = shared.model.borrow().service("ReplicatedFirst");
    first.map_or(0, |first| scan(shared, lua, first))
}

/// Starts the client scripts that are in the local player's containers now, and from
/// then on each one that arrives there. Returns how many were started now.
pub(crate) fn start(shared: &Rc<Shared>, lua: &Lua, player: InstanceId) -> usize {
    if !shared.client.listening.replace(true) {
        let mut model = shared.model.borrow_mut();
        let root = model.root();
        // A script that arrives anywhere is looked at once.
        let arrived = listener(shared, |shared, lua, id| {
            consider(shared, lua, id);
        });
        let _ = model.connect(root, Signal::DescendantAdded, arrived);
        // A character that was in the tree before the player named it was not a
        // client container when its scripts arrived.
        let weak = Rc::downgrade(shared);
        let new_character: Listener = Rc::new(move |_: &[Value]| {
            let Some(shared) = weak.upgrade() else {
                return;
            };
            let Some(lua) = shared.lua.try_upgrade() else {
                return;
            };
            let character = shared
                .client
                .player
                .get()
                .and_then(|player| character_of(&shared.model.borrow(), player));
            if let Some(character) = character {
                scan(&shared, &lua, character);
            }
        });
        for signal in [
            Signal::property_changed("Character"),
            Signal::named("CharacterAdded"),
        ] {
            let _ = model.connect(player, signal, new_character.clone());
        }
    }
    let roots: Vec<InstanceId> = {
        let model = shared.model.borrow();
        [
            model.service("ReplicatedFirst"),
            Some(player),
            character_of(&model, player),
        ]
        .into_iter()
        .flatten()
        .collect()
    };
    roots.into_iter().map(|root| scan(shared, lua, root)).sum()
}
