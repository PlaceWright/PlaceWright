//! The methods of `AssetService` that make an asset of the Roblox platform. There is no
//! platform to make one on here, so each says that it failed, as it would there.

use std::rc::Rc;

use mlua::{Lua, Table};
use placewright_core::Value;

use super::{add_waiting, Start, Try, ASSETS};
use crate::runtime::call::{fail, instance_of, missing, Args};
use crate::runtime::Shared;
use crate::OutputLevel;

pub(super) const METHODS: &[(&str, &str)] = &[
    ("PromptCreateAssetAsync", ASSETS),
    ("PromptCreatePlatformContentAsync", ASSETS),
    ("CreateAssetAsync", ASSETS),
    ("CreateAssetVersionAsync", ASSETS),
    ("CreatePlatformContentAsync", ASSETS),
];

const WHY: &str = "assets cannot be made on the platform from here";

pub(super) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let starts: [Start; METHODS.len()] = [
        |s, _, args| prompt(s, args, "PromptCreateAssetAsync", "PromptCreateAssetResult"),
        |s, _, args| {
            let (name, result) = (
                "PromptCreatePlatformContentAsync",
                "PromptCreatePlatformContentResult",
            );
            prompt(s, args, name, result)
        },
        |s, _, args| create(s, args, "CreateAssetAsync"),
        |s, _, args| create(s, args, "CreateAssetVersionAsync"),
        |_, _, _| Ok(Box::new(|_, _| fail(WHY))),
    ];
    for ((name, _), start) in METHODS.iter().zip(starts) {
        add_waiting(lua, shared, raw, name, &[ASSETS], start)?;
    }
    Ok(())
}

fn prompt(s: &Shared, args: &Args, name: &str, result: &'static str) -> mlua::Result<Try> {
    /// `UploadFailed`, of both enums.
    const FAILED: u32 = 4;
    if !crate::remote::decides(s) {
        return fail(format!("{name} can only be called on the server"));
    }
    if instance_of(args.get(1)).is_none() {
        return missing(1);
    }
    failed(s, args, 2, name, Value::enum_item(result, FAILED))
}

fn create(s: &Shared, args: &Args, name: &str) -> mlua::Result<Try> {
    /// `CreateAssetResult.UploadFailed`.
    const FAILED: u32 = 3;
    failed(
        s,
        args,
        1,
        name,
        Value::enum_item("CreateAssetResult", FAILED),
    )
}

/// Gives a result that says it failed and no asset, for the object that is argument `n`.
fn failed(s: &Shared, args: &Args, n: usize, name: &str, result: Value) -> mlua::Result<Try> {
    if instance_of(args.get(n)).is_none() {
        return missing(n);
    }
    s.emit(OutputLevel::Warn, &format!("{name}: {WHY}"));
    Ok(Box::new(move |lua, s| {
        let told = [s.to_lua(lua, &result)?, mlua::Value::Nil];
        Ok(Some(told.into_iter().collect()))
    }))
}
