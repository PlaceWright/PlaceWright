//! `VideoFrame` as scripts see it. The client that shows it plays it.

use std::rc::Rc;

use mlua::{Lua, MultiValue};
use placewright_core::{video, InstanceId};

use crate::runtime::call::{or_fail, Args};
use crate::runtime::services::{nothing, Does, ServiceMethod};
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::Shared;

pub(crate) const SIGNALS: (&str, &[&str]) = (
    video::CLASS,
    &[
        video::LOADED,
        video::PLAYED,
        video::PAUSED,
        video::ENDED,
        video::DID_LOOP,
    ],
);

pub(crate) const METHODS: &[ServiceMethod] = &[
    (video::CLASS, "Play", Does::Answers(play)),
    (video::CLASS, "Pause", Does::Answers(pause)),
];

fn play(_: &Lua, s: &Rc<Shared>, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    or_fail(video::play(&mut s.model.borrow_mut(), id))?;
    flush_if_immediate(s);
    nothing()
}

fn pause(_: &Lua, s: &Rc<Shared>, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    or_fail(video::pause(&mut s.model.borrow_mut(), id))?;
    flush_if_immediate(s);
    nothing()
}

/// A script set `Playing`, which tells as `Play` and `Pause` do.
pub(super) fn was_set(s: &Shared, id: InstanceId, property: &str) {
    if property == "Playing" && s.model.borrow().is_a(id, video::CLASS) == Ok(true) {
        // Fails only for an instance already gone.
        let _ = video::tell(&mut s.model.borrow_mut(), id);
    }
}
