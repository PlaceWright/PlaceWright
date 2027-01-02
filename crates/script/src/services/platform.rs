//! What Roblox's own platform answers about badges, a player's account and policy, and
//! what it takes in of a game's analytics, for a game that has no platform behind it.
//!
//! Each answers as Roblox does for a player who has nothing there. What asks after
//! something that does not exist fails, as there. The answers are listed in
//! `.claude/docs/features/platform.md`.

use std::rc::Rc;

use mlua::{Lua, MultiValue, Table, Thread, Value as LuaValue};
use placewright_core::InstanceId;

use crate::assets::details;
use crate::characters::players::with_id;
use crate::remote::decides;
use crate::remote::session::local_player;
use crate::runtime::call::{cannot_cast, fail, instance_of, Args};
use crate::runtime::services::{nothing, settle, Does, ServiceMethod};
use crate::runtime::Shared;

const BADGES: &str = "BadgeService";
const USERS: &str = "UserService";
const POLICY: &str = "PolicyService";
const ANALYTICS: &str = "AnalyticsService";

pub(super) const METHODS: &[ServiceMethod] = &[
    (BADGES, "UserHasBadgeAsync", Does::Waits(has_badge)),
    (BADGES, "UserHasBadge", Does::Waits(has_badge)),
    (BADGES, "AwardBadgeAsync", Does::Waits(award)),
    (BADGES, "AwardBadge", Does::Waits(award)),
    (BADGES, "GetUserBadgesAsync", Does::Waits(badges_of)),
    (BADGES, "CheckUserBadgesAsync", Does::Waits(badges_of)),
    (BADGES, "GetBadgeInfoAsync", Does::Waits(badge_info)),
    (BADGES, "IsDisabled", Does::Waits(is_disabled)),
    (BADGES, "IsLegal", Does::Waits(is_legal)),
    (USERS, "GetUserInfosByUserIdsAsync", Does::Waits(infos)),
    (POLICY, "GetPolicyInfoForPlayerAsync", Does::Waits(policy)),
    (POLICY, "CanViewBrandProjectAsync", Does::Waits(brand)),
    (ANALYTICS, "LogCustomEvent", Does::Answers(log)),
    (ANALYTICS, "LogEconomyEvent", Does::Answers(log)),
    (ANALYTICS, "LogFunnelStepEvent", Does::Answers(log)),
    (ANALYTICS, "LogJourneyEvent", Does::Answers(log)),
    (
        ANALYTICS,
        "LogOnboardingFunnelStepEvent",
        Does::Answers(log),
    ),
    (ANALYTICS, "LogProgressionEvent", Does::Answers(log)),
    (ANALYTICS, "LogProgressionStartEvent", Does::Answers(log)),
    (ANALYTICS, "LogProgressionCompleteEvent", Does::Answers(log)),
    (ANALYTICS, "LogProgressionFailEvent", Does::Answers(log)),
    (ANALYTICS, "FireCustomEvent", Does::Answers(log_older)),
    (ANALYTICS, "FireEvent", Does::Answers(log_older)),
    (
        ANALYTICS,
        "FireInGameEconomyEvent",
        Does::Answers(log_older),
    ),
    (ANALYTICS, "FireLogEvent", Does::Answers(log_older)),
    (
        ANALYTICS,
        "FirePlayerProgressionEvent",
        Does::Answers(log_older),
    ),
];

type Waiting = mlua::Result<()>;

/// What `GetPolicyInfoForPlayerAsync` says: what a player does is not held back, and what
/// needs Roblox, its ads, its shop and its avatar maker, is not there for them.
const RULES: [(&str, bool); 9] = [
    ("AreAdsAllowed", false),
    ("ArePaidRandomItemsRestricted", false),
    ("IsContentSharingAllowed", true),
    ("IsEligibleToPurchaseCommerceProduct", false),
    ("IsEndlessContentAutoplayAllowed", true),
    ("IsEndlessContentLoadAllowed", true),
    ("IsPaidItemTradingAllowed", true),
    ("IsPhotoToAvatarAllowed", false),
    ("IsSubjectToChinaPolicies", false),
];

fn answer(lua: &Lua, shared: &Shared, thread: Thread, value: LuaValue) -> Waiting {
    settle(shared, lua, thread, Ok(vec![value]));
    Ok(())
}

fn list(value: &LuaValue) -> mlua::Result<&Table> {
    match value {
        LuaValue::Table(list) => Ok(list),
        other => cannot_cast(other, "Array"),
    }
}

/// The user named by the first argument. A client may ask of its own player alone.
fn user(shared: &Shared, args: &Args) -> mlua::Result<i64> {
    let user = args.cast_number(1)? as i64;
    if !decides(shared) {
        let own = local_player(shared);
        let model = shared.model.borrow();
        if own.map(|own| model.read(own).whole("UserId", 0)) != Some(user) {
            return fail(format!(
                "{} can only be called for the local player from a client",
                args.name()
            ));
        }
    }
    Ok(user)
}

/// The player that the first argument is.
fn player(shared: &Shared, args: &Args) -> mlua::Result<InstanceId> {
    let given = args.get(1);
    let is = |id: &InstanceId| shared.model.borrow().is_a(*id, "Player") == Ok(true);
    match instance_of(given) {
        Some(id) if is(&id) => Ok(id),
        Some(_) => fail("Instance was not a player"),
        None => cannot_cast(given, "Instance"),
    }
}

/// The game has no badges, so nobody has one.
fn has_badge(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> Waiting {
    user(shared, args)?;
    args.cast_number(2)?;
    answer(lua, shared, thread, LuaValue::Boolean(false))
}

fn award(lua: &Lua, shared: &Rc<Shared>, _: InstanceId, args: &Args, thread: Thread) -> Waiting {
    if !decides(shared) {
        return fail(format!(
            "{} can only be called from the server",
            args.name()
        ));
    }
    args.cast_number(1)?;
    args.cast_number(2)?;
    answer(lua, shared, thread, LuaValue::Boolean(false))
}

fn badges_of(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> Waiting {
    user(shared, args)?;
    list(args.get(2))?;
    let none = LuaValue::Table(lua.create_table()?);
    answer(lua, shared, thread, none)
}

fn badge_info(_: &Lua, _: &Rc<Shared>, _: InstanceId, args: &Args, _: Thread) -> Waiting {
    let badge = args.cast_number(1)? as i64;
    fail(format!("there is no badge with the id {badge}"))
}

/// No badge can be awarded.
fn is_disabled(
    lua: &Lua,
    shared: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> Waiting {
    args.cast_number(1)?;
    answer(lua, shared, thread, LuaValue::Boolean(true))
}

/// Always true, as documented.
fn is_legal(lua: &Lua, shared: &Rc<Shared>, _: InstanceId, args: &Args, thread: Thread) -> Waiting {
    args.cast_number(1)?;
    answer(lua, shared, thread, LuaValue::Boolean(true))
}

/// Who is here is known. Anyone else is left out, as Roblox leaves out an id of nobody.
fn infos(lua: &Lua, shared: &Rc<Shared>, _: InstanceId, args: &Args, thread: Thread) -> Waiting {
    let told = lua.create_table()?;
    let mut seen = Vec::new();
    for wanted in list(args.get(1))?.sequence_values::<f64>() {
        let user = wanted? as i64;
        let model = shared.model.borrow();
        let Some(player) = with_id(&model, user).filter(|_| !seen.contains(&user)) else {
            continue;
        };
        seen.push(user);
        let read = model.read(player);
        let name = model.name(player).unwrap_or_default().to_string();
        let shown = match read.text("DisplayName") {
            Some(shown) if !shown.is_empty() => shown.to_string(),
            _ => name.clone(),
        };
        let info = lua.create_table()?;
        info.raw_set("Id", user)?;
        info.raw_set("Username", name)?;
        info.raw_set("DisplayName", shown)?;
        info.raw_set("HasVerifiedBadge", read.flag("HasVerifiedBadge", false))?;
        told.raw_push(info)?;
    }
    answer(lua, shared, thread, LuaValue::Table(told))
}

fn policy(lua: &Lua, shared: &Rc<Shared>, _: InstanceId, args: &Args, thread: Thread) -> Waiting {
    let player = player(shared, args)?;
    if !decides(shared) && local_player(shared) != Some(player) {
        return fail("This method cannot be called on the client for a non-local player");
    }
    details::when_known(shared, lua, move |shared, lua| {
        let told = (|| {
            let told = lua.create_table()?;
            for (name, is) in RULES {
                told.raw_set(name, is)?;
            }
            let offers = details::offers_subscriptions(shared, lua);
            told.raw_set("IsEligibleToPurchaseSubscription", offers)?;
            told.raw_set("AllowedExternalLinkReferences", lua.create_table()?)?;
            Ok(vec![LuaValue::Table(told)])
        })();
        settle(shared, lua, thread, told);
    });
    Ok(())
}

/// There is no brand project to be seen.
fn brand(lua: &Lua, shared: &Rc<Shared>, _: InstanceId, args: &Args, thread: Thread) -> Waiting {
    if !decides(shared) {
        return fail("CanViewBrandProjectAsync can only be called from the server");
    }
    player(shared, args)?;
    args.cast_string(2)?;
    answer(lua, shared, thread, LuaValue::Boolean(false))
}

/// Takes an event of a player. Nobody gathers them.
fn log(_: &Lua, shared: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    player(shared, args)?;
    if args.get(2).is_nil() {
        args.cast_string(2)?;
    }
    nothing()
}

fn log_older(_: &Lua, _: &Rc<Shared>, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    nothing()
}
