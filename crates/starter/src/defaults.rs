//! The default scripts, from `assets/scripts/` in the repo. All are original work,
//! written from the documented behaviour of the default controls and camera.

use placewright_core::{DataModel, Error, InstanceId, Value};

/// A default script: the name its instance gets, and its source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DefaultScript {
    /// The name of the `LocalScript`.
    pub name: &'static str,
    /// The Luau source.
    pub source: &'static str,
}

/// Turns the keyboard, gamepads and fingers into `Humanoid:Move` and `Humanoid.Jump`.
pub const CONTROL: DefaultScript = DefaultScript {
    name: "DefaultControl",
    source: include_str!("../../../assets/scripts/control.luau"),
};

/// The module a place's scripts turn the controls off by. It has the name such scripts
/// look for.
pub const PLAYER_MODULE: DefaultScript = DefaultScript {
    name: PLACE_PLAYER_MODULE,
    source: include_str!("../../../assets/scripts/player_module.luau"),
};

/// The follow camera.
pub const CAMERA: DefaultScript = DefaultScript {
    name: "DefaultCamera",
    source: include_str!("../../../assets/scripts/camera.luau"),
};

/// Plays idle, walk, jump or fall on a character.
pub const ANIMATE: DefaultScript = DefaultScript {
    name: "DefaultAnimate",
    source: include_str!("../../../assets/scripts/animate.luau"),
};

/// Plays the sounds of every player's character: its steps, jumps, falls and death.
pub const SOUNDS: DefaultScript = DefaultScript {
    name: "DefaultSounds",
    source: include_str!("../../../assets/scripts/sounds.luau"),
};

/// The row of the player's tools, and the keys and the mouse that take and use them.
pub const TOOLS: DefaultScript = DefaultScript {
    name: "DefaultTools",
    source: include_str!("../../../assets/scripts/tools.luau"),
};

/// Shows how fast the vehicle goes that the player drives.
pub const SPEED: DefaultScript = DefaultScript {
    name: "DefaultSpeed",
    source: include_str!("../../../assets/scripts/speed.luau"),
};

/// Shows each character's name and health over its head.
pub const NAMES: DefaultScript = DefaultScript {
    name: "DefaultNames",
    source: include_str!("../../../assets/scripts/names.luau"),
};

/// Shows who is here, by team, with their `leaderstats`.
pub const PLAYER_LIST: DefaultScript = DefaultScript {
    name: "DefaultPlayerList",
    source: include_str!("../../../assets/scripts/player_list.luau"),
};

/// Shows what a gamepad or the keyboard has selected in the interface.
pub const SELECTION: DefaultScript = DefaultScript {
    name: "DefaultSelection",
    source: include_str!("../../../assets/scripts/selection.luau"),
};

/// Shows what `StarterGui:SetCore("SendNotification")` asks for.
pub const NOTIFICATIONS: DefaultScript = DefaultScript {
    name: "DefaultNotifications",
    source: include_str!("../../../assets/scripts/notifications.luau"),
};

/// Shows how much health the player's character has while it is hurt.
pub const HEALTH: DefaultScript = DefaultScript {
    name: "DefaultHealth",
    source: include_str!("../../../assets/scripts/health.luau"),
};

/// The name of a place's own script that replaces the default control and camera.
pub const PLACE_PLAYER_MODULE: &str = "PlayerModule";
/// The name of a place's own script that replaces the default animation script.
pub const PLACE_ANIMATE: &str = "Animate";

/// The name of a place's own script that replaces the default sounds script.
pub const PLACE_CHARACTER_SOUNDS: &str = "RbxCharacterSounds";

/// The default scripts.
pub const ALL: [DefaultScript; 12] = [
    PLAYER_MODULE,
    CONTROL,
    CAMERA,
    ANIMATE,
    SOUNDS,
    TOOLS,
    SPEED,
    NAMES,
    PLAYER_LIST,
    SELECTION,
    NOTIFICATIONS,
    HEALTH,
];

/// Whether the instance is one of the default scripts, wherever it is: in a starter
/// container, or a copy in a player's `PlayerScripts` or in a character. It is a
/// `LocalScript`, or for the player module a `ModuleScript`, with a default script's name and that script's source, so a place's
/// own script is never one, whatever it is called.
///
/// A game server and each client put the default scripts into their own trees from
/// their own builds, so a server never tells a client of one.
pub fn is_default(model: &DataModel, id: InstanceId) -> bool {
    let (Ok(class), Ok(name)) = (model.class_name(id), model.name(id)) else {
        return false;
    };
    let Some(script) = ALL.iter().find(|script| script.name == &*name) else {
        return false;
    };
    if &*class != class_of(script) {
        return false;
    }
    matches!(model.set_value(id, "Source"), Ok(Some(Value::String(source))) if **source == *script.source)
}

/// The class a default script is of.
fn class_of(script: &DefaultScript) -> &'static str {
    match script.name {
        PLACE_PLAYER_MODULE => "ModuleScript",
        _ => "LocalScript",
    }
}

/// Which default scripts the host wants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wanted {
    /// The control script.
    pub control: bool,
    /// The camera script.
    pub camera: bool,
    /// The animation script.
    pub animate: bool,
    /// The sounds script.
    pub sounds: bool,
    /// The tools script.
    pub tools: bool,
    /// The speed display.
    pub speed: bool,
    /// The names script.
    pub names: bool,
    /// The list of players.
    pub player_list: bool,
    /// The selection script.
    pub selection: bool,
    /// The notifications.
    pub notifications: bool,
    /// The health bar.
    pub health: bool,
}

impl Wanted {
    /// All of them.
    pub const ALL: Wanted = Wanted {
        control: true,
        camera: true,
        animate: true,
        sounds: true,
        tools: true,
        speed: true,
        names: true,
        player_list: true,
        selection: true,
        notifications: true,
        health: true,
    };
}

/// What [`install`] put into the place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Installed {
    /// The names of the scripts added, in the order added.
    pub scripts: Vec<&'static str>,
}

/// The child of `StarterPlayer` of this class, made if the place has none.
fn container(
    model: &mut DataModel,
    starter_player: InstanceId,
    class: &str,
) -> Result<InstanceId, Error> {
    // `StarterCharacterScripts` derives from `StarterPlayerScripts`, so the class
    // must match exactly.
    for child in model.children(starter_player)? {
        if &*model.class_name(child)? == class {
            return Ok(child);
        }
    }
    let made = model.create_unchecked(class)?;
    model.set(made, "Name", Value::string(class))?;
    model.set_parent(made, Some(starter_player))?;
    Ok(made)
}

fn has_child(model: &DataModel, parent: InstanceId, names: &[&str]) -> bool {
    names
        .iter()
        .any(|name| matches!(model.find_first_child(parent, name), Ok(Some(_))))
}

fn add(
    model: &mut DataModel,
    parent: InstanceId,
    script: DefaultScript,
    installed: &mut Installed,
) -> Result<(), Error> {
    let instance = model.create_unchecked(class_of(&script))?;
    model.set(instance, "Name", Value::string(script.name))?;
    model.set_unchecked(instance, "Source", Value::string(script.source))?;
    model.set_parent(instance, Some(parent))?;
    installed.scripts.push(script.name);
    Ok(())
}

/// Puts the default scripts into the place's starter containers unless the place brings its own:
///
/// - the control and camera scripts go into `StarterPlayerScripts`, unless it holds a
///   child named `PlayerModule` or `StarterPlayer.CreateDefaultPlayerModule` is false.
///   Either is left out on its own if a child already has its name. The player module
///   comes with the control script;
/// - the animation script goes into `StarterCharacterScripts`, unless it holds a
///   child named `Animate` or one of the script's own name;
/// - the sounds script goes into `StarterPlayerScripts`, unless it holds a child
///   named `RbxCharacterSounds` or one of the script's own name;
/// - the tools, the speed, the names, the player list, the selection, the
///   notifications and the health bar scripts go into
///   `StarterPlayerScripts`, each unless it holds a child of the script's own name.
///
/// `StarterPlayer` and the two containers are made if the place lacks them. The host
/// calls this once, before any player joins. A game server calls it on the place and
/// a client on its copy, once the place's own starter scripts have arrived, so both
/// leave out the same ones.
pub fn install(model: &mut DataModel, wanted: Wanted) -> Result<Installed, Error> {
    let mut installed = Installed::default();
    let starter_player = model.create_service("StarterPlayer")?;
    let player_scripts = container(model, starter_player, "StarterPlayerScripts")?;
    let character_scripts = container(model, starter_player, "StarterCharacterScripts")?;

    let create_module = !matches!(
        model.get(starter_player, "CreateDefaultPlayerModule"),
        Ok(Value::Bool(false))
    );
    if create_module && !has_child(model, player_scripts, &[PLACE_PLAYER_MODULE]) {
        if wanted.control && !has_child(model, player_scripts, &[CONTROL.name]) {
            add(model, player_scripts, PLAYER_MODULE, &mut installed)?;
        }
        for (script, wanted) in [(CONTROL, wanted.control), (CAMERA, wanted.camera)] {
            if wanted && !has_child(model, player_scripts, &[script.name]) {
                add(model, player_scripts, script, &mut installed)?;
            }
        }
    }
    if wanted.animate && !has_child(model, character_scripts, &[PLACE_ANIMATE, ANIMATE.name]) {
        add(model, character_scripts, ANIMATE, &mut installed)?;
    }
    let own_sounds = [PLACE_CHARACTER_SOUNDS, SOUNDS.name];
    if wanted.sounds && !has_child(model, player_scripts, &own_sounds) {
        add(model, player_scripts, SOUNDS, &mut installed)?;
    }
    for (script, wanted) in [
        (TOOLS, wanted.tools),
        (SPEED, wanted.speed),
        (NAMES, wanted.names),
        (PLAYER_LIST, wanted.player_list),
        (SELECTION, wanted.selection),
        (NOTIFICATIONS, wanted.notifications),
        (HEALTH, wanted.health),
    ] {
        if wanted && !has_child(model, player_scripts, &[script.name]) {
            add(model, player_scripts, script, &mut installed)?;
        }
    }
    Ok(installed)
}
