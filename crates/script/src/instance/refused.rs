//! What Roblox has and keeps from a game's own scripts, saying so: a member that is there
//! and may not be used.

use std::rc::Rc;

use mlua::{Lua, MultiValue};
use placewright_core::{DataModel, InstanceId};

use crate::runtime::call::{fail, Args};
use crate::runtime::services::{Does, ServiceMethod};
use crate::runtime::Shared;

/// The properties: the class, the name and what a script lacks to use it.
const PROPERTIES: [(&str, &str, &str); 5] = [
    ("StarterGui", "ProcessUserInput", "Plugin"),
    ("StarterGui", "VirtualCursorMode", "PluginOrOpenCloud"),
    ("ViewportFrame", "IsMirrored", "RobloxScript"),
    ("VideoPlayer", "InternalVideoUsage", "InternalTest"),
    ("VideoPlayer", "MaximumResolution", "InternalTest"),
];

/// The methods, which only a plugin may call.
pub(crate) const METHODS: &[ServiceMethod] = &[
    ("WorldRoot", "IKMoveTo", Does::Answers(ik_move_to)),
    ("WorldRoot", "StepPhysics", Does::Answers(step_physics)),
    ("Terrain", "ConvertToSmooth", Does::Answers(convert)),
    ("TerrainRegion", "ConvertToSmooth", Does::Answers(convert)),
    (
        "Workspace",
        "ApplyRecommendedStreamingSettings",
        Does::Answers(apply_streaming_settings),
    ),
];

/// Why a script may not `read` or `write` a property, if it may not.
pub(super) fn of(model: &DataModel, id: InstanceId, key: &str, does: &str) -> Option<String> {
    let is = |class: &str| model.is_a(id, class) == Ok(true);
    if key == crate::runtime::settings::QUALITY && does == "write" && is("UserGameSettings") {
        let why = "The current thread cannot set 'render quality level' (lacking capability RobloxScript)";
        return Some(why.to_owned());
    }
    let (class, _, lacks) = PROPERTIES.iter().find(|(_, name, _)| *name == key)?;
    is(class)
        .then(|| format!("The current thread cannot {does} '{key}' (lacking capability {lacks})"))
}

/// The error of a call only a plugin may make.
pub(crate) fn call<T>(name: &str) -> mlua::Result<T> {
    fail(format!(
        "The current thread cannot call '{name}' (lacking capability Plugin)"
    ))
}

/// The error of a call only Roblox's own scripts may make.
pub(crate) fn call_of_roblox<T>(name: &str) -> mlua::Result<T> {
    fail(format!(
        "The current thread cannot call '{name}' (lacking capability RobloxScript)"
    ))
}

fn ik_move_to(_: &Lua, _: &Rc<Shared>, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    call("IKMoveTo")
}

fn convert(_: &Lua, _: &Rc<Shared>, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    call("ConvertToSmooth")
}

fn apply_streaming_settings(
    _: &Lua,
    _: &Rc<Shared>,
    _: InstanceId,
    _: &Args,
) -> mlua::Result<MultiValue> {
    call("ApplyRecommendedStreamingSettings")
}

fn step_physics(_: &Lua, _: &Rc<Shared>, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    call("StepPhysics")
}
