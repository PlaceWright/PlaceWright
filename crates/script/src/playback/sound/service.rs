//! `SoundService`: its methods, the mixer's time, and the listener a place has by default.

use std::rc::Rc;

use mlua::{IntoLuaMulti, Lua, MultiValue, Table};
use placewright_core::value::EnumValue;
use placewright_core::{constraint, DataModel, InstanceId, Value};
use placewright_sound::Reading;

use super::{is, passing, players, space, SoundState, SERVICE};
use crate::remote::session;
use crate::runtime::call::{add_methods, cannot_cast, fail, instance_of, missing, Args, Method};
use crate::runtime::Shared;
use crate::values::from_lua;

const LIST: [(&str, Method); 4] = [
    ("GetListener", get_listener),
    ("SetListener", set_listener),
    ("GetMixerTime", mixer_time),
    ("PlayLocalSound", play_local),
];

pub(super) const METHODS: [(&str, &str); 4] = [
    ("GetListener", SERVICE),
    ("SetListener", SERVICE),
    ("GetMixerTime", SERVICE),
    ("PlayLocalSound", SERVICE),
];

pub(super) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    add_methods(lua, shared, raw, SERVICE, &LIST)
}

/// The mixer's time as scripts are told it: the seconds the host's output has played, or
/// where nothing is heard, those that were simulated. It never goes back.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Mixer {
    now: f64,
    /// How far it is ahead of the output's own time, while the output says it.
    ahead: Option<f64>,
}

impl Mixer {
    pub(super) fn now(self) -> f64 {
        self.now
    }

    /// The output's own time for one of the mixer's.
    pub(super) fn of_output(self, at: f64) -> f64 {
        at - self.ahead.unwrap_or(0.0)
    }

    pub(super) fn heard(self, reading: Option<&Reading>) -> Mixer {
        let Some(reading) = reading else {
            return Mixer {
                ahead: None,
                ..self
            };
        };
        let ahead = self.ahead.unwrap_or(self.now - reading.time);
        Mixer {
            now: self.now.max(reading.time + ahead),
            ahead: Some(ahead),
        }
    }
}

pub(super) fn pass_time(state: &SoundState, dt: f64) {
    let mut mixer = state.mixer.get();
    if mixer.ahead.is_none() {
        mixer.now += dt;
        state.mixer.set(mixer);
    }
}

fn mixer_time(lua: &Lua, s: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    s.sound.mixer.get().now().into_lua_multi(lua)
}

fn play_local(_: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let Some(sound) = players::sound_given(s, args) else {
        return fail("SoundService:PlayLocalSound expects a Sound object.");
    };
    passing::play_local(s, sound);
    Ok(MultiValue::new())
}

fn get_listener(lua: &Lua, s: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let set = s.sound.listener.borrow().clone();
    let (kind, what) = set.unwrap_or((0, Value::Nil));
    let kind = Value::Enum(EnumValue {
        enum_name: "ListenerType".into(),
        value: kind,
    });
    (s.to_lua(lua, &kind)?, s.to_lua(lua, &what)?).into_lua_multi(lua)
}

fn set_listener(_: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let given = args.get(1);
    let kind = match from_lua(given) {
        Ok(Value::Enum(item)) if &*item.enum_name == "ListenerType" => item.value,
        Ok(Value::Number(number)) if (0.0..4.0).contains(&number) => number as u32,
        Ok(Value::Nil) => return missing(1),
        _ => return cannot_cast(given, "ListenerType"),
    };
    let wrong = |what: &str| fail(format!("SoundService:SetListener value given {what}"));
    let what = match kind {
        0 => Value::Nil,
        1 => match from_lua(args.get(2)) {
            Ok(frame @ Value::CFrame(_)) => frame,
            _ => {
                return wrong("is not a valid CFrame when given Enum.ListenerType.CFrame");
            }
        },
        _ => match instance_of(args.get(2)) {
            None => return wrong("is not a valid instance"),
            Some(object) if space::frame_of(&s.model.borrow(), object).is_none() => {
                return wrong("does not have a location");
            }
            Some(object) => Value::Instance(Some(object)),
        },
    };
    s.sound.listener.replace(Some((kind, what)));
    Ok(MultiValue::new())
}

/// The listener a place has by default, on a client: an `AudioListener` at the camera or
/// at the character, wired to an `AudioDeviceOutput`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DefaultListener {
    /// The camera or the part it is at.
    holder: InstanceId,
    listener: InstanceId,
    output: InstanceId,
}

/// What the default listener is to be at.
enum Location {
    Camera(InstanceId),
    Character(InstanceId),
}

fn location(model: &DataModel, player: InstanceId) -> Option<Location> {
    let service = model.service(SERVICE)?;
    let camera = || space::camera(model).map(Location::Camera);
    match model
        .read(service)
        .item_name("DefaultListenerLocation")
        .as_deref()?
    {
        "Camera" => camera(),
        "Character" => {
            let character = model.read(player).instance("Character")?;
            placewright_core::model::primary_part(model, character).map(Location::Character)
        }
        // It goes with the voices of players, which are heard through the same.
        "Default" => {
            let voice = model.read(model.service("VoiceChatService")?);
            let on = voice.flag("EnableDefaultVoice", false)
                && voice.item_name("UseAudioApi").as_deref() == Some("Enabled");
            on.then(camera).flatten()
        }
        _ => None,
    }
}

/// Makes the default listener, and keeps it with the camera or the character.
pub(super) fn keep_listener(shared: &Shared) {
    if !shared.sound.heard.get() {
        return;
    }
    let Some(player) = session::local_player(shared) else {
        return;
    };
    let mut model = shared.model.borrow_mut();
    let Some(location) = location(&model, player) else {
        return;
    };
    let (Location::Camera(holder) | Location::Character(holder)) = location;
    let mut kept = shared.sound.default_listener.borrow_mut();
    // One a script took away is not made again until there is another place for it.
    if kept.is_some_and(|kept| kept.holder == holder) {
        return;
    }
    let made = make(&mut model, &location, *kept);
    *kept = made.ok().or(*kept);
}

fn make(
    model: &mut DataModel,
    location: &Location,
    before: Option<DefaultListener>,
) -> Result<DefaultListener, placewright_core::Error> {
    let alive = |model: &DataModel, id| model.contains(id) && model.is_destroyed(id) == Ok(false);
    let output = match before.filter(|before| alive(model, before.output)) {
        Some(before) => before.output,
        None => {
            let output = model.create("AudioDeviceOutput")?;
            let service = model.service(SERVICE);
            model.set_parent(output, service)?;
            output
        }
    };
    let (holder, parent) = match *location {
        Location::Camera(camera) => (camera, camera),
        Location::Character(part) => {
            let attachment = model.create(constraint::ATTACHMENT)?;
            model.set_parent(attachment, Some(part))?;
            (part, attachment)
        }
    };
    let listener = match before.filter(|before| alive(model, before.listener)) {
        Some(before) => before.listener,
        None => {
            let listener = model.create("AudioListener")?;
            let wire = model.create("Wire")?;
            model.set(wire, "SourceInstance", Value::Instance(Some(listener)))?;
            model.set(wire, "TargetInstance", Value::Instance(Some(output)))?;
            model.set_parent(wire, Some(listener))?;
            listener
        }
    };
    model.set_parent(listener, Some(parent))?;
    Ok(DefaultListener {
        holder,
        listener,
        output,
    })
}

/// Has a listener that is at a character turn as the camera does.
pub(super) fn turned(shared: &Shared, model: &DataModel, listener: InstanceId) -> bool {
    let kept = shared.sound.default_listener.borrow();
    kept.is_some_and(|kept| kept.listener == listener && !is(model, kept.holder, "Camera"))
}
