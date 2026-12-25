//! What puts a description on a character, makes a character or a description, or says
//! what somebody wears: each waits for the models that the description names.

use std::rc::Rc;

use mlua::{Lua, Table, Thread, Value as LuaValue};
use placewright_core::humanoid::CLASS as HUMANOID;
use placewright_core::{InstanceId, Value};
use placewright_players::appearance::{description, DESCRIPTION};

use super::instance_arg;
use super::looks::{item_name, warn};
use crate::assets::details::{name_of, when_known};
use crate::assets::models::when;
use crate::runtime::call::{or_fail, Args};
use crate::runtime::services::{settle, Does, ServiceMethod};
use crate::runtime::Shared;

const PLAYERS: &str = "Players";

pub(crate) const METHODS: &[ServiceMethod] = &[
    (HUMANOID, "ApplyDescription", Does::Waits(apply)),
    (HUMANOID, "ApplyDescriptionAsync", Does::Waits(apply)),
    (HUMANOID, "ApplyDescriptionReset", Does::Waits(apply_reset)),
    (
        HUMANOID,
        "ApplyDescriptionResetAsync",
        Does::Waits(apply_reset),
    ),
    (
        PLAYERS,
        "CreateHumanoidModelFromDescription",
        Does::Waits(model_from),
    ),
    (
        PLAYERS,
        "CreateHumanoidModelFromDescriptionAsync",
        Does::Waits(model_from),
    ),
    (
        PLAYERS,
        "CreateHumanoidModelFromUserId",
        Does::Waits(model_of_user),
    ),
    (
        PLAYERS,
        "CreateHumanoidModelFromUserIdAsync",
        Does::Waits(model_of_user),
    ),
    (
        PLAYERS,
        "GetHumanoidDescriptionFromUserId",
        Does::Waits(of_user),
    ),
    (
        PLAYERS,
        "GetHumanoidDescriptionFromUserIdAsync",
        Does::Waits(of_user),
    ),
    (
        PLAYERS,
        "GetHumanoidDescriptionFromOutfitId",
        Does::Waits(of_outfit),
    ),
    (
        PLAYERS,
        "GetHumanoidDescriptionFromOutfitIdAsync",
        Does::Waits(of_outfit),
    ),
    (PLAYERS, "GetCharacterAppearanceAsync", Does::Waits(worn_by)),
    (
        PLAYERS,
        "GetCharacterAppearanceInfoAsync",
        Does::Waits(worn_info),
    ),
];

/// What a call gives the script that waits for it.
type Given = mlua::Result<Vec<LuaValue>>;

/// Resumes the thread with what `then` gives once the models `description` names have
/// come. The description may be changed meanwhile: a call goes by what it says now.
fn dressed(
    shared: &Rc<Shared>,
    lua: &Lua,
    thread: Thread,
    of: InstanceId,
    then: impl FnOnce(&Rc<Shared>, &Lua, InstanceId) -> Given + 'static,
) {
    let needs = {
        let model = shared.model.borrow();
        shared.players.borrow().needs(&model, of)
    };
    if needs.is_empty() {
        let given = then(shared, lua, of);
        return settle(shared, lua, thread, given);
    }
    let kept = or_fail(shared.model.borrow_mut().clone_tree(of));
    let kept = match kept {
        Ok(kept) => kept,
        Err(error) => return settle(shared, lua, thread, Err(error)),
    };
    when(shared, lua, needs, move |shared, lua| {
        let given = then(shared, lua, kept);
        let _ = shared.model.borrow_mut().destroy(kept);
        settle(shared, lua, thread, given);
    });
}

fn put(shared: &Shared, humanoid: InstanceId, of: InstanceId, reset: bool) -> Given {
    let dressed = {
        let mut server = shared.players.borrow_mut();
        server.dress(&mut shared.model.borrow_mut(), humanoid, of, reset)
    };
    warn(shared);
    or_fail(dressed).map(|()| Vec::new())
}

fn apply(
    lua: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let of = instance_arg(shared, args, 1, DESCRIPTION)?;
    dressed(shared, lua, thread, of, move |shared, _, of| {
        put(shared, id, of, false)
    });
    Ok(())
}

fn apply_reset(
    lua: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let of = instance_arg(shared, args, 1, DESCRIPTION)?;
    dressed(shared, lua, thread, of, move |shared, _, of| {
        put(shared, id, of, true)
    });
    Ok(())
}

fn instance(shared: &Shared, lua: &Lua, id: InstanceId) -> Given {
    Ok(vec![shared.instance(lua, id)?])
}

fn build(shared: &Shared, lua: &Lua, of: InstanceId, classic: bool) -> Given {
    let built = {
        let mut server = shared.players.borrow_mut();
        server.build_model(&mut shared.model.borrow_mut(), of, classic)
    };
    warn(shared);
    instance(shared, lua, or_fail(built)?)
}

fn model_from(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let of = instance_arg(shared, args, 1, DESCRIPTION)?;
    let classic = item_name(shared, args, 2, "HumanoidRigType")? == "R6";
    dressed(shared, lua, thread, of, move |shared, lua, of| {
        build(shared, lua, of, classic)
    });
    Ok(())
}

/// The description of a user, made for this call.
fn description_of(shared: &Shared, user: i64) -> mlua::Result<InstanceId> {
    let mut server = shared.players.borrow_mut();
    or_fail(server.description_of(&mut shared.model.borrow_mut(), user))
}

/// As [`dressed`], by the description of a user, which goes once `then` is done.
fn by_user(
    shared: &Rc<Shared>,
    lua: &Lua,
    thread: Thread,
    user: i64,
    then: impl FnOnce(&Rc<Shared>, &Lua, InstanceId) -> Given + 'static,
) {
    when_known(shared, lua, move |shared, lua| {
        match description_of(shared, user) {
            Ok(of) => {
                dressed(shared, lua, thread, of, then);
                // One that waits has a copy of its own.
                let _ = shared.model.borrow_mut().destroy(of);
            }
            Err(error) => settle(shared, lua, thread, Err(error)),
        }
    });
}

fn model_of_user(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let user = args.cast_number(1)? as i64;
    by_user(shared, lua, thread, user, |shared, lua, of| {
        build(shared, lua, of, false)
    });
    Ok(())
}

fn of_user(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let user = args.cast_number(1)? as i64;
    when_known(shared, lua, move |shared, lua| {
        let made = description_of(shared, user);
        let made = made.and_then(|made| instance(shared, lua, made));
        settle(shared, lua, thread, made);
    });
    Ok(())
}

fn of_outfit(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let outfit = args.cast_number(1)? as i64;
    when_known(shared, lua, move |shared, lua| {
        let made = {
            let mut server = shared.players.borrow_mut();
            or_fail(server.outfit(&mut shared.model.borrow_mut(), outfit))
        };
        let made = made.and_then(|made| instance(shared, lua, made));
        settle(shared, lua, thread, made);
    });
    Ok(())
}

fn worn_by(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let user = args.cast_number(1)? as i64;
    by_user(shared, lua, thread, user, |shared, lua, of| {
        let made = {
            let mut server = shared.players.borrow_mut();
            or_fail(server.worn_model(&mut shared.model.borrow_mut(), of))
        };
        instance(shared, lua, made?)
    });
    Ok(())
}

/// The scales of `GetCharacterAppearanceInfoAsync`, with the property that has each.
const SCALES: [(&str, &str, f64); 6] = [
    ("bodyType", "BodyTypeScale", 0.0),
    ("head", "HeadScale", 1.0),
    ("height", "HeightScale", 1.0),
    ("proportion", "ProportionScale", 0.0),
    ("depth", "DepthScale", 1.0),
    ("width", "WidthScale", 1.0),
];

/// Its limbs: the start of the name of each, and the property that has its colour.
const LIMBS: [(&str, &str); 6] = [
    ("head", "HeadColor"),
    ("torso", "TorsoColor"),
    ("leftArm", "LeftArmColor"),
    ("rightArm", "RightArmColor"),
    ("leftLeg", "LeftLegColor"),
    ("rightLeg", "RightLegColor"),
];

fn worn_info(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let user = args.cast_number(1)? as i64;
    when_known(shared, lua, move |shared, lua| {
        let told = description_of(shared, user).and_then(|of| {
            let told = info(shared, lua, of);
            let _ = shared.model.borrow_mut().destroy(of);
            told
        });
        let told = told.map(|told| vec![LuaValue::Table(told)]);
        settle(shared, lua, thread, told);
    });
    Ok(())
}

fn info(shared: &Shared, lua: &Lua, of: InstanceId) -> mlua::Result<Table> {
    let told = lua.create_table()?;
    let model = shared.model.borrow();
    let read = model.read(of);
    let assets = lua.create_table()?;
    for (id, number, name) in description::assets(&model, of) {
        let kind = lua.create_table()?;
        kind.raw_set("id", number)?;
        kind.raw_set("name", name)?;
        let one = lua.create_table()?;
        one.raw_set("id", id)?;
        one.raw_set("assetType", kind)?;
        one.raw_set("name", name_of(shared, id)?)?;
        assets.raw_push(one)?;
    }
    told.raw_set("assets", assets)?;
    let (ids, colors) = (lua.create_table()?, lua.create_table()?);
    for (limb, property) in LIMBS {
        let color = read.color(property, [0.0; 3]);
        let brick = placewright_classdata::nearest_brick_color(color) as u16;
        ids.raw_set(format!("{limb}ColorId"), brick)?;
        let color = shared.to_lua(lua, &Value::Color3(color))?;
        colors.raw_set(format!("{limb}Color3"), color)?;
    }
    told.raw_set("bodyColors", ids)?;
    told.raw_set("bodyColor3s", colors)?;
    told.raw_set("defaultPantsApplied", read.whole("Pants", 0) == 0)?;
    told.raw_set("defaultShirtApplied", read.whole("Shirt", 0) == 0)?;
    told.raw_set("playerAvatarType", "R15")?;
    let scales = lua.create_table()?;
    for (name, property, usual) in SCALES {
        scales.raw_set(name, read.wide_number(property, usual))?;
    }
    told.raw_set("scales", scales)?;
    let emotes = lua.create_table()?;
    let known = description::emotes(&model, of);
    for (name, slot) in description::equipped(&model, of) {
        let ids = known.iter().find(|(own, _)| *own == name);
        let one = lua.create_table()?;
        one.raw_set("assetId", ids.and_then(|(_, ids)| ids.first().copied()))?;
        one.raw_set("assetName", name)?;
        one.raw_set("position", slot)?;
        emotes.raw_push(one)?;
    }
    told.raw_set("emotes", emotes)?;
    Ok(told)
}
