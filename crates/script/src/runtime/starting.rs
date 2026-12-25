//! Which scripts run on this side of the game, and when each starts and stops.
//!
//! A runtime runs server scripts if the host says so at startup with
//! [`Runtime::start_scripts`](crate::Runtime::start_scripts), and client scripts if it
//! names a local player with
//! [`Runtime::start_client_scripts`](crate::Runtime::start_client_scripts). Nothing here
//! asks which side it is on otherwise.
//!
//! A script starts when it is enabled and somewhere its kind runs, at startup or whenever
//! that comes to be so. It stops when it is disabled or destroyed, when its `RunContext`
//! changes, or when it goes to a place in the tree that its kind does not run in; one that
//! is taken out of the tree goes on.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use mlua::Lua;
use placewright_core::datamodel::MOVED_WITHIN;
use placewright_core::{DataModel, InstanceId, Listener, Signal, Value};

use crate::instance::{source_of, stored};
use crate::runtime::Shared;

/// Where a `Script` with the older `RunContext` runs on the server.
const SERVER_SERVICES: [&str; 2] = ["Workspace", "ServerScriptService"];
/// The other service a `Script` whose `RunContext` is Server runs in.
const SHARED_SERVICE: &str = "ReplicatedStorage";
/// The child of a player whose scripts, those of its tools, run on the server too.
const BACKPACK: &str = "Backpack";

/// The children of a player whose scripts run for that player.
const PLAYER_CONTAINERS: [&str; 3] = ["PlayerScripts", "PlayerGui", BACKPACK];
/// The service whose scripts run on a client before anything else has come.
const FIRST_SERVICE: &str = "ReplicatedFirst";
/// The other places a `Script` whose `RunContext` is Client runs in.
const CLIENT_SERVICES: [&str; 2] = ["Workspace", SHARED_SERVICE];
const STARTER_CONTAINERS: [&str; 2] = ["StarterPlayerScripts", "StarterCharacterScripts"];

/// The properties that decide whether a script runs.
const SETTINGS: [&str; 3] = ["Disabled", "Enabled", "RunContext"];

/// The numbers of `Enum.RunContext`.
const LEGACY: u32 = 0;
const SERVER: u32 = 1;
const CLIENT: u32 = 2;

/// Which side of the game a runtime runs the scripts of.
#[derive(Default)]
pub(crate) struct ScriptState {
    /// Whether it runs server scripts.
    serves: Cell<bool>,
    /// The local player, whose client scripts it runs.
    player: Cell<Option<InstanceId>>,
    /// Whether only the scripts of `ReplicatedFirst` have started for that player.
    loading: Cell<bool>,
    /// Whether scripts that arrive are looked at yet.
    watches: Cell<bool>,
    /// The scripts whose settings are listened to.
    watched: RefCell<HashSet<InstanceId>>,
    /// The settings each script last started with.
    started: RefCell<HashMap<InstanceId, Option<u32>>>,
}

impl ScriptState {
    /// Whether the game has yet to load here. A server's tree was whole before its first
    /// script ran.
    pub(crate) fn is_loading(&self) -> bool {
        self.loading.get()
    }

    /// How many connections to the instance are the runtime's own, to hear of the settings
    /// of a script.
    pub(crate) fn own_connections(&self, id: InstanceId) -> usize {
        if self.watched.borrow().contains(&id) {
            SETTINGS.len() + 1
        } else {
            0
        }
    }
}

/// The kind of a script that is enabled: which of [`LEGACY`], [`SERVER`] and [`CLIENT`]
/// its `RunContext` is, or `None` for a `LocalScript`.
fn enabled_kind(model: &DataModel, id: InstanceId) -> Option<Option<u32>> {
    let is = |property: &str, value: bool| stored(model, id, property) == Some(Value::Bool(value));
    if is("Disabled", true) || is("Enabled", false) {
        return None;
    }
    match model.class_name(id).ok().as_deref() {
        Some("Script") => match stored(model, id, "RunContext") {
            Some(Value::Enum(item)) => Some(Some(item.value)),
            _ => Some(Some(LEGACY)),
        },
        Some("LocalScript") => Some(None),
        _ => None,
    }
}

fn character_of(model: &DataModel, player: InstanceId) -> Option<InstanceId> {
    model.read(player).instance("Character")
}

/// The instances above `id`, its parent first.
fn above(model: &DataModel, id: InstanceId) -> impl Iterator<Item = InstanceId> + '_ {
    let parent = |id: InstanceId| model.parent(id).ok().flatten();
    std::iter::successors(parent(id), move |id| parent(*id))
}

/// Whether the instance is in one of the services.
fn in_service(model: &DataModel, id: InstanceId, services: &[&str]) -> bool {
    above(model, id).any(|above| {
        services
            .iter()
            .any(|service| model.service(service) == Some(above))
    })
}

/// Whether the instance is in a player's own container of one of the classes. `player`
/// limits it to one player.
fn in_player(
    model: &DataModel,
    id: InstanceId,
    classes: &[&str],
    player: Option<InstanceId>,
) -> bool {
    above(model, id).any(|above| {
        let class = model.class_name(above).unwrap_or_default();
        let holder = model.parent(above).ok().flatten();
        classes.contains(&&*class)
            && holder.is_some_and(|holder| match player {
                Some(player) => holder == player,
                None => model.is_a(holder, "Player") == Ok(true),
            })
    })
}

/// Whether the instance is somewhere a `LocalScript` runs for this player: in the
/// player's `PlayerScripts`, `PlayerGui` or `Backpack`, in its character, or in
/// `ReplicatedFirst`.
fn in_client_container(model: &DataModel, id: InstanceId, player: InstanceId) -> bool {
    let character = character_of(model, player);
    in_player(model, id, &PLAYER_CONTAINERS, Some(player))
        || in_service(model, id, &[FIRST_SERVICE])
        || character.is_some_and(|character| model.is_descendant_of(id, character) == Ok(true))
}

/// Whether the instance is a script that runs here: enabled, of a kind this side runs,
/// and in a place that kind runs in.
fn runs_here(state: &ScriptState, model: &DataModel, id: InstanceId) -> bool {
    let Some(kind) = enabled_kind(model, id) else {
        return false;
    };
    match kind {
        Some(LEGACY | SERVER) => {
            state.serves.get()
                && (in_service(model, id, &SERVER_SERVICES)
                    || in_player(model, id, &[BACKPACK], None)
                    || (kind == Some(SERVER) && in_service(model, id, &[SHARED_SERVICE])))
        }
        Some(CLIENT) => state.player.get().is_some_and(|player| {
            in_client_container(model, id, player)
                || in_service(model, id, &CLIENT_SERVICES)
                || above(model, id).any(|above| {
                    let class = model.class_name(above).unwrap_or_default();
                    STARTER_CONTAINERS.contains(&&*class)
                })
        }),
        // Studio's plugins run what is left.
        Some(_) => false,
        None => state
            .player
            .get()
            .is_some_and(|player| in_client_container(model, id, player)),
    }
}

/// A listener that runs `action` with the runtime and the event's arguments.
fn listener(
    shared: &Rc<Shared>,
    action: impl Fn(&Rc<Shared>, &Lua, &[Value]) + 'static,
) -> Listener {
    let weak = Rc::downgrade(shared);
    Rc::new(move |args: &[Value]| {
        let Some(shared) = weak.upgrade() else {
            return;
        };
        if let Some(lua) = shared.lua.try_upgrade() {
            action(&shared, &lua, args);
        }
    })
}

/// Listens to the settings of a script that decide whether it runs, once.
fn watch(shared: &Rc<Shared>, id: InstanceId) {
    if !shared.scripts.watched.borrow_mut().insert(id) {
        return;
    }
    let mut model = shared.model.borrow_mut();
    let changed = listener(shared, move |shared, lua, _| {
        consider(shared, lua, id);
    });
    for property in SETTINGS {
        // Fails only for an instance that is gone.
        let _ = model.connect(id, Signal::property_changed(property), changed.clone());
    }
    let destroying = listener(shared, move |shared, _, _| {
        shared.scripts.watched.borrow_mut().remove(&id);
        shared.scripts.started.borrow_mut().remove(&id);
        shared.stop_script(id);
    });
    let _ = model.connect(id, Signal::Destroying, destroying);
}

/// Whether the property is one that decides whether a script runs.
pub(crate) fn is_setting(property: &str) -> bool {
    SETTINGS.contains(&property)
}

/// Stops a script at once if its settings are no longer those it started with. A script
/// that writes them calls this, so that one disabled and enabled again starts afresh:
/// the change's own event starts it if it is to run.
pub(crate) fn settings_written(shared: &Shared, id: InstanceId) {
    let started = shared.scripts.started.borrow().get(&id).copied();
    if started.is_some() && started != enabled_kind(&shared.model.borrow(), id) {
        shared.stop_script(id);
    }
}

/// Starts the instance if it is a script that is to run here and does not yet. Returns
/// whether it was started.
fn consider(shared: &Rc<Shared>, lua: &Lua, id: InstanceId) -> bool {
    {
        let model = shared.model.borrow();
        let is_script = model.is_a(id, "Script") == Ok(true);
        if !is_script || model.is_destroyed(id) != Ok(false) {
            return false;
        }
    }
    watch(shared, id);
    // The host or the other side may have changed them, with no script's write.
    settings_written(shared, id);
    if shared.running.is_running(id) {
        let stays = {
            let model = shared.model.borrow();
            runs_here(&shared.scripts, &model, id)
                || model.is_descendant_of(id, model.root()) != Ok(true)
        };
        if !stays {
            shared.stop_script(id);
        }
        return false;
    }
    let (name, source, kind) = {
        let model = shared.model.borrow();
        if !runs_here(&shared.scripts, &model, id) {
            return false;
        }
        (
            model.full_name(id).unwrap_or_default(),
            source_of(&model, id),
            enabled_kind(&model, id).flatten(),
        )
    };
    shared.scripts.started.borrow_mut().insert(id, kind);
    shared.start(lua, &name, &source, Some(id));
    true
}

/// Starts every script under `root` that is due. Returns how many.
fn scan(shared: &Rc<Shared>, lua: &Lua, root: InstanceId) -> usize {
    let found = shared.model.borrow().descendants(root).unwrap_or_default();
    found
        .into_iter()
        .filter(|&id| consider(shared, lua, id))
        .count()
}

/// Looks at each script that arrives anywhere from now on.
fn watch_arrivals(shared: &Rc<Shared>) {
    if shared.scripts.watches.replace(true) {
        return;
    }
    let mut model = shared.model.borrow_mut();
    let root = model.root();
    let arrived = listener(shared, |shared, lua, args| {
        if let Some(Value::Instance(Some(id))) = args.first() {
            consider(shared, lua, *id);
        }
    });
    let _ = model.connect(root, Signal::DescendantAdded, arrived);
    // The root sees nothing arrive when an instance goes from one of its services to
    // another.
    let moved = listener(shared, |shared, lua, args| {
        if let Some(Value::Instance(Some(id))) = args.first() {
            consider(shared, lua, *id);
            scan(shared, lua, *id);
        }
    });
    let _ = model.connect(root, Signal::named(MOVED_WITHIN), moved);
}

/// Runs server scripts here: starts those that are due now, and from then on each when it
/// is. Returns how many were started now.
pub(crate) fn start_server(shared: &Rc<Shared>, lua: &Lua) -> usize {
    shared.scripts.serves.set(true);
    watch_arrivals(shared);
    let roots: Vec<InstanceId> = {
        let model = shared.model.borrow();
        let players = std::iter::once("Players");
        let services = SERVER_SERVICES.into_iter().chain([SHARED_SERVICE]);
        services
            .chain(players)
            .filter_map(|service| model.service(service))
            .collect()
    };
    roots.into_iter().map(|root| scan(shared, lua, root)).sum()
}

/// Makes `player` the local player and starts the client scripts of `ReplicatedFirst`,
/// which run before the game counts as loaded. Returns how many.
pub(crate) fn start_first(shared: &Rc<Shared>, lua: &Lua, player: InstanceId) -> usize {
    if shared.scripts.player.replace(Some(player)).is_none() {
        shared.scripts.loading.set(true);
    }
    let first = shared.model.borrow().service(FIRST_SERVICE);
    first.map_or(0, |first| scan(shared, lua, first))
}

/// The game has loaded for the local player: `Loaded` fires, once.
pub(crate) fn loaded(shared: &Rc<Shared>, player: InstanceId) {
    if !shared.scripts.loading.replace(false) {
        return;
    }
    {
        // A character that was in the tree before the player named it was not a client
        // container when its scripts arrived.
        let new_character = listener(shared, |shared, lua, _| {
            let player = shared.scripts.player.get();
            let character = player.and_then(|player| character_of(&shared.model.borrow(), player));
            if let Some(character) = character {
                scan(shared, lua, character);
            }
        });
        let mut model = shared.model.borrow_mut();
        for signal in [
            Signal::property_changed("Character"),
            Signal::named("CharacterAdded"),
        ] {
            let _ = model.connect(player, signal, new_character.clone());
        }
    }
    let root = shared.model.borrow().root();
    crate::world::streaming::has_all(shared, player);
    crate::runtime::signal::fire(shared, root, "Loaded", &[]);
}

/// Starts the local player's client scripts that are due now, and from then on each when
/// it is. Returns how many were started now.
pub(crate) fn start_client(shared: &Rc<Shared>, lua: &Lua, player: InstanceId) -> usize {
    watch_arrivals(shared);
    let roots: Vec<InstanceId> = {
        let model = shared.model.borrow();
        let first = model.service(FIRST_SERVICE);
        let character = character_of(&model, player);
        let services = CLIENT_SERVICES.into_iter().chain(["StarterPlayer"]);
        [first, Some(player), character]
            .into_iter()
            .flatten()
            .chain(services.filter_map(|service| model.service(service)))
            .collect()
    };
    roots.into_iter().map(|root| scan(shared, lua, root)).sum()
}
