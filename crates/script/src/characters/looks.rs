//! The script API of how a character looks: accessories, limbs, descriptions put on and
//! read back, and what is left of the older ways to ask for it.

use mlua::{IntoLuaMulti, Lua, MultiValue, ObjectLike, Value as LuaValue};
use placewright_core::humanoid::CLASS as HUMANOID;
use placewright_core::value::asset::reference_to;
use placewright_core::{InstanceId, Value};
use placewright_players::appearance::{description, DESCRIPTION};

use super::{instance_arg, list, nothing, optional, Methods};
use crate::runtime::call::{cannot_cast, fail, missing, or_fail, Args};
use crate::runtime::{OutputLevel, Shared};
use crate::values::from_lua;

pub(super) const HUMANOID_METHODS: Methods = (
    HUMANOID,
    &[
        ("AddAccessory", add_accessory),
        ("GetAccessories", get_accessories),
        ("RemoveAccessories", remove_accessories),
        ("ApplyDescription", apply),
        ("ApplyDescriptionAsync", apply),
        ("ApplyDescriptionReset", apply_reset),
        ("ApplyDescriptionResetAsync", apply_reset),
        ("GetAppliedDescription", applied),
        ("BuildRigFromAttachments", build_rig),
        ("ReplaceBodyPartR15", replace_part),
        ("GetBodyPartR15", body_part),
        ("GetLimb", limb),
        ("PlayEmote", play_emote),
        ("PlayEmoteAsync", play_emote),
        ("LoadAnimation", load_animation),
        ("loadAnimation", load_animation),
        ("GetPlayingAnimationTracks", playing_tracks),
    ],
);

pub(super) const PLAYERS_METHODS: Methods = (
    "Players",
    &[
        ("CreateHumanoidModelFromDescription", model_from),
        ("CreateHumanoidModelFromDescriptionAsync", model_from),
        ("CreateHumanoidModelFromUserId", model_of_user),
        ("CreateHumanoidModelFromUserIdAsync", model_of_user),
        ("GetHumanoidDescriptionFromUserId", description_of_user),
        ("GetHumanoidDescriptionFromUserIdAsync", description_of_user),
    ],
);

pub(super) const PLAYER_METHODS: Methods = (
    "Player",
    &[
        ("LoadCharacterWithHumanoidDescription", load_as),
        ("LoadCharacterWithHumanoidDescriptionAsync", load_as),
        ("ClearCharacterAppearance", clear),
        ("LoadCharacterAppearance", put_on),
        ("ClearCachedAvatarAppearance", ignored),
    ],
);

type Answer = mlua::Result<MultiValue>;

/// Passes on what the server has to say to the developer.
pub(crate) fn warn(shared: &Shared) {
    let warnings = shared.players.borrow_mut().take_warnings();
    for text in warnings {
        shared.emit(OutputLevel::Warn, &text);
    }
}

fn ignored(_: &Lua, _: &Shared, _: InstanceId, _: &Args) -> Answer {
    nothing()
}

fn add_accessory(_: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> Answer {
    let accessory = instance_arg(shared, args, 1, "Accoutrement")?;
    let mut server = shared.players.borrow_mut();
    or_fail(server.add_accessory(&mut shared.model.borrow_mut(), id, accessory))?;
    nothing()
}

fn get_accessories(lua: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> Answer {
    let worn = shared
        .players
        .borrow()
        .accessories(&shared.model.borrow(), id);
    list(lua, shared, &worn)
}

fn remove_accessories(_: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> Answer {
    let mut model = shared.model.borrow_mut();
    let worn = shared.players.borrow().accessories(&model, id);
    for accessory in worn {
        or_fail(model.destroy(accessory))?;
    }
    nothing()
}

fn put_description(shared: &Shared, id: InstanceId, args: &Args, reset: bool) -> Answer {
    let description = instance_arg(shared, args, 1, DESCRIPTION)?;
    let dressed = {
        let mut server = shared.players.borrow_mut();
        server.dress(&mut shared.model.borrow_mut(), id, description, reset)
    };
    warn(shared);
    or_fail(dressed)?;
    nothing()
}

fn apply(_: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> Answer {
    put_description(shared, id, args, false)
}

fn apply_reset(_: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> Answer {
    put_description(shared, id, args, true)
}

fn applied(lua: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> Answer {
    let described = description::describe(&mut shared.model.borrow_mut(), id);
    optional(lua, shared, Some(or_fail(described)?))
}

fn build_rig(_: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> Answer {
    let mut server = shared.players.borrow_mut();
    or_fail(server.build_rig(&mut shared.model.borrow_mut(), id))?;
    nothing()
}

/// The name of an enum item given as an item, a name or a number.
fn item_name(shared: &Shared, args: &Args, index: usize, of: &str) -> mlua::Result<String> {
    let given = args.get(index);
    if given.is_nil() {
        return missing(index);
    }
    let model = shared.model.borrow();
    let named = match from_lua(given) {
        Ok(Value::Enum(item)) if &*item.enum_name == of => {
            model.class_db().enum_item(of, item.value)
        }
        Ok(Value::String(name)) => model.class_db().enum_item(of, &*name),
        Ok(Value::Number(n)) if n >= 0.0 => model.class_db().enum_item(of, n as u32),
        _ => None,
    };
    match named {
        Some(item) => Ok(item.name.to_string()),
        None => cannot_cast(given, of),
    }
}

/// An item of an enum by its name, as a script gets it.
fn item(lua: &Lua, shared: &Shared, of: &str, name: &str) -> Answer {
    let number = {
        let model = shared.model.borrow();
        model.class_db().enum_item(of, name).map(|item| item.value)
    };
    let value = Value::enum_item(of, number.unwrap_or(0));
    shared.to_lua(lua, &value)?.into_lua_multi(lua)
}

fn replace_part(lua: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> Answer {
    let name = item_name(shared, args, 1, "BodyPartR15")?;
    let part = instance_arg(shared, args, 2, "BasePart")?;
    let name = match name.as_str() {
        "RootPart" => "HumanoidRootPart",
        "Unknown" => return false.into_lua_multi(lua),
        name => name,
    };
    let mut server = shared.players.borrow_mut();
    let replaced = server.replace_part(&mut shared.model.borrow_mut(), id, name, part);
    or_fail(replaced)?.into_lua_multi(lua)
}

/// The name of a part, if the `Humanoid`'s character holds it.
fn own_part(shared: &Shared, id: InstanceId, args: &Args) -> mlua::Result<Option<String>> {
    let part = instance_arg(shared, args, 1, "BasePart")?;
    let model = shared.model.borrow();
    let own = model.parent(part) == model.parent(id) && model.parent(id) != Ok(None);
    let name = model.name(part).ok().filter(|_| own);
    Ok(name.map(|name| name.to_string()))
}

fn body_part(lua: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> Answer {
    let name = own_part(shared, id, args)?;
    let name = match name.as_deref() {
        Some("HumanoidRootPart") => "RootPart",
        Some(name) => name,
        None => "Unknown",
    };
    let known = {
        let model = shared.model.borrow();
        model.class_db().enum_item("BodyPartR15", name).is_some()
    };
    let name = if known { name } else { "Unknown" };
    item(lua, shared, "BodyPartR15", name)
}

fn limb(lua: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> Answer {
    let Some(name) = own_part(shared, id, args)? else {
        return fail("the part is not one of the Humanoid's character");
    };
    let limb = placewright_players::appearance::body::limb_of(&name);
    item(lua, shared, "Limb", limb.unwrap_or("Unknown"))
}

/// The `Animator` of a `Humanoid`, made if it has none, as a script holds it.
fn animator(lua: &Lua, shared: &Shared, id: InstanceId) -> mlua::Result<mlua::AnyUserData> {
    let animator = {
        let mut model = shared.model.borrow_mut();
        match or_fail(model.find_first_child_of_class(id, "Animator"))? {
            Some(animator) => animator,
            None => {
                let animator = or_fail(model.create("Animator"))?;
                or_fail(model.set_parent(animator, Some(id)))?;
                animator
            }
        }
    };
    match shared.instance(lua, animator)? {
        LuaValue::UserData(animator) => Ok(animator),
        _ => fail("the Animator is gone"),
    }
}

/// `Humanoid:LoadAnimation`: as its `Animator`'s.
fn load_animation(lua: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> Answer {
    let animation = args.get(1).clone();
    let animator = animator(lua, shared, id)?;
    animator.call_method("LoadAnimation", animation)
}

fn playing_tracks(lua: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> Answer {
    animator(lua, shared, id)?.call_method("GetPlayingAnimationTracks", ())
}

/// `Humanoid:PlayEmoteAsync`: plays the first emote of that name in the description the
/// `Humanoid` wears.
fn play_emote(lua: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> Answer {
    let name = args.cast_string(1)?;
    let animation = {
        let mut model = shared.model.borrow_mut();
        let worn = or_fail(model.find_first_child_of_class(id, DESCRIPTION))?;
        let emotes = worn.map(|worn| description::emotes(&model, worn));
        let mut emotes = emotes.unwrap_or_default().into_iter();
        let ids = emotes.find(|(own, _)| *own == name).map(|(_, ids)| ids);
        let Some(emote) = ids.and_then(|ids| ids.first().copied()) else {
            return fail(format!(
                "{name} is not a valid member of HumanoidDescription"
            ));
        };
        let animation = or_fail(model.create("Animation"))?;
        let content = Value::string(reference_to(emote.max(0) as u64));
        or_fail(model.set(animation, "Name", Value::string(name)))?;
        or_fail(model.set(animation, "AnimationId", content))?;
        animation
    };
    let animation = shared.instance(lua, animation)?;
    let track: LuaValue = animator(lua, shared, id)?.call_method("LoadAnimation", animation)?;
    if let LuaValue::UserData(track) = &track {
        let action = Value::enum_item("AnimationPriority", 2);
        track.set("Priority", shared.to_lua(lua, &action)?)?;
        track.call_method::<()>("Play", ())?;
    }
    true.into_lua_multi(lua)
}

fn model_from(lua: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> Answer {
    let description = instance_arg(shared, args, 1, DESCRIPTION)?;
    let classic = item_name(shared, args, 2, "HumanoidRigType")? == "R6";
    build(lua, shared, description, classic)
}

fn build(lua: &Lua, shared: &Shared, description: InstanceId, classic: bool) -> Answer {
    let built = {
        let mut server = shared.players.borrow_mut();
        server.build_model(&mut shared.model.borrow_mut(), description, classic)
    };
    warn(shared);
    optional(lua, shared, Some(or_fail(built)?))
}

fn described(shared: &Shared, args: &Args) -> mlua::Result<InstanceId> {
    let user = args.cast_number(1)? as i64;
    let mut server = shared.players.borrow_mut();
    or_fail(server.description_of(&mut shared.model.borrow_mut(), user))
}

fn model_of_user(lua: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> Answer {
    let description = described(shared, args)?;
    let built = build(lua, shared, description, false);
    or_fail(shared.model.borrow_mut().destroy(description))?;
    built
}

fn description_of_user(lua: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> Answer {
    let description = described(shared, args)?;
    optional(lua, shared, Some(description))
}

fn load_as(_: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> Answer {
    let description = instance_arg(shared, args, 1, DESCRIPTION)?;
    let loaded = {
        let mut server = shared.players.borrow_mut();
        server.load_character_as(&mut shared.model.borrow_mut(), id, Some(description))
    };
    warn(shared);
    or_fail(loaded)?;
    nothing()
}

fn clear(_: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> Answer {
    let mut server = shared.players.borrow_mut();
    or_fail(server.clear_appearance(&mut shared.model.borrow_mut(), id))?;
    nothing()
}

/// `Player:LoadCharacterAppearance`: puts one thing where its class goes.
fn put_on(_: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> Answer {
    let Some(asset) = args.optional_instance(1)? else {
        return missing(1);
    };
    let mut model = shared.model.borrow_mut();
    let is = |classes: &[&str]| {
        let mut classes = classes.iter();
        classes.any(|class| model.is_a(asset, class) == Ok(true))
    };
    let character = model.read(id).instance("Character");
    let to = if is(&["Accoutrement", "Clothing", "CharacterAppearance"]) {
        character
    } else if is(&["Decal", "DataModelMesh"]) {
        character.and_then(|character| model.find_first_child(character, "Head").ok()?)
    } else if is(&["Tool"]) {
        or_fail(model.find_first_child_of_class(id, "StarterGear"))?
    } else {
        None
    };
    if let Some(to) = to {
        or_fail(model.set_parent(asset, Some(to)))?;
    }
    nothing()
}
