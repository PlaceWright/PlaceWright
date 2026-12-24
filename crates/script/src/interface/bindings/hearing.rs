//! What an input says to the bindings that name it, and which of them hear it.

use placewright_core::input::Motion;
use placewright_core::{InstanceId, Reader};

use super::{actions, bindings, context_of, contexts, is_enabled, key_of, settle, WAYS};
use crate::interface::report::{key_number, Report, Source};
use crate::runtime::Shared;

/// One key of what an input says to the bindings, by its `KeyCode` number.
#[derive(Clone, Copy, Debug)]
struct Said {
    key: u32,
    value: [f32; 3],
    /// Whether it is a movement, which is over when the frame is.
    passing: bool,
}

/// What an input says to bindings, which name some keys that are no `KeyCode` of its
/// `InputObject`.
fn said(shared: &Shared, report: &Report) -> Vec<Said> {
    let key = |name: &str, value: [f32; 3], passing: bool| Said {
        key: key_number(shared, name),
        value,
        passing,
    };
    let seconds = shared.bindings.seconds.get().max(1.0 / 1000.0);
    let speed = |delta: [f32; 3]| delta.map(|n| n / seconds);
    let down = if report.is_over() { 0.0 } else { 1.0 };
    let [x, y, z] = report.position;
    let place = [x, y + placewright_gui::INSET];
    match report.source {
        Source::Key(_) => vec![Said {
            key: report.key_code,
            value: [down, 0.0, 0.0],
            passing: false,
        }],
        Source::Button(button) => vec![key(button.key_name(), [down, 0.0, 0.0], false)],
        Source::Movement => vec![
            key("MousePosition", [place[0], place[1], 1.0], false),
            key("MouseX", [place[0], 0.0, 0.0], false),
            key("MouseY", [place[1], 0.0, 0.0], false),
            key("MouseDelta", speed(report.delta), true),
        ],
        Source::Wheel => vec![key("MouseWheel", speed([z, 0.0, 0.0]), true)],
        Source::Touch(_) => vec![
            key("TouchPosition", [place[0], place[1], down], false),
            key("TouchDelta", speed(report.delta), true),
        ],
        Source::PadButton(..) => vec![Said {
            key: report.key_code,
            value: [z, 0.0, 0.0],
            passing: false,
        }],
        Source::Stick(_, stick) => {
            let name = stick.name();
            let way = |way: &str, value: f32| {
                key(&format!("{name}{way}"), [value.max(0.0), 0.0, 0.0], false)
            };
            vec![
                key(name, [x, y, 0.0], false),
                way("Up", y),
                way("Down", -y),
                way("Right", x),
                way("Left", -x),
            ]
        }
        _ => Vec::new(),
    }
}

/// Tells the bindings of `actions`, which are those of one priority, of an input. One
/// that is not `open` to them only ends what began before. Says whether a context keeps
/// it from those below.
pub(in crate::interface) fn hear(
    shared: &Shared,
    report: &Report,
    actions: &[InstanceId],
    open: bool,
) -> bool {
    let all = said(shared, report);
    hear_said(shared, &all, actions, open)
}

fn hear_said(shared: &Shared, all: &[Said], actions: &[InstanceId], open: bool) -> bool {
    let mut sunk = false;
    for &action in actions {
        let mut changed = false;
        {
            let model = shared.model.borrow();
            for binding in bindings(&model, action) {
                let of = model.read(binding);
                if of.item("Type", 0) != 0 {
                    continue;
                }
                for said in all.iter().filter(|said| names(&of, said.key)) {
                    changed |= told(shared, &of, *said, open);
                    let context = context_of(&model, action);
                    sunk |= context.is_some_and(|id| model.read(id).flag("Sink", false));
                }
            }
        }
        if changed {
            settle(shared, action);
        }
    }
    sunk && open
}

/// Keeps what is held, whoever takes it: modifiers ask.
pub(in crate::interface) fn note(shared: &Shared, report: &Report) {
    let mut held = shared.bindings.held.borrow_mut();
    for said in said(shared, report) {
        if said.value == [0.0; 3] {
            held.remove(&said.key);
        } else if !said.passing {
            held.insert(said.key, said.value);
        }
    }
}

/// Whether a binding names a key.
fn names(of: &Reader<'_>, key: u32) -> bool {
    key != 0 && (key_of(of, "KeyCode") == key || WAYS.iter().any(|(way, _)| key_of(of, way) == key))
}

/// Whether what a binding needs besides its key is held.
fn modified(shared: &Shared, of: &Reader<'_>) -> bool {
    let state = &shared.bindings;
    let held = state.held.borrow();
    ["PrimaryModifier", "SecondaryModifier"].iter().all(|name| {
        let key = key_of(of, name);
        key == 0 || held.contains_key(&key)
    }) && of
        .instance("UIModifier")
        .is_none_or(|button| state.buttons.borrow().contains(&button))
}

/// Tells one binding of a key it names. Says whether that changed what it was told.
fn told(shared: &Shared, of: &Reader<'_>, said: Said, open: bool) -> bool {
    let state = &shared.bindings;
    let key = (of.id, said.key);
    let mut told = state.told.borrow_mut();
    let there = told.contains_key(&key);
    if said.value == [0.0; 3] {
        return told.remove(&key).is_some();
    }
    let of_finger = matches!(said.key, 1034 | 1049);
    let index = of.whole("PointerIndex", 0);
    let other_finger = of_finger && index != 0 && index != state.pointer.get();
    // What began before its modifier does not count, and what began with it goes on.
    if !open || other_finger || (!there && !modified(shared, of)) {
        return false;
    }
    let value = match told.get(&key) {
        // Movements within one frame add up.
        Some(before) if said.passing => [0, 1, 2].map(|i| before[i] + said.value[i]),
        _ => said.value,
    };
    if said.passing {
        state.passing.borrow_mut().push(key);
    }
    told.insert(key, value) != Some(value)
}

/// A button of the interface went down or came up.
pub(in crate::interface) fn button(shared: &Shared, button: InstanceId, down: bool) {
    let state = &shared.bindings;
    {
        let mut buttons = state.buttons.borrow_mut();
        buttons.retain(|own| *own != button);
        if down {
            buttons.push(button);
        }
    }
    let mut changed = Vec::new();
    {
        let model = shared.model.borrow();
        for action in actions(&model) {
            if !is_enabled(&model, action) && down {
                continue;
            }
            for binding in bindings(&model, action) {
                let of = model.read(binding);
                if of.instance("UIButton") != Some(button) || of.item("Type", 0) != 0 {
                    continue;
                }
                // Number 0 is no key: it stands for the button.
                let said = Said {
                    key: 0,
                    value: [f32::from(u8::from(down)), 0.0, 0.0],
                    passing: false,
                };
                if told(shared, &of, said, true) {
                    changed.push(action);
                }
            }
        }
    }
    for action in changed {
        settle(shared, action);
    }
}

/// A sensor spoke.
pub(in crate::interface) fn sensed(shared: &Shared, motion: Motion) {
    let said = match motion {
        Motion::Acceleration(value) => vec![("LinearAcceleration", value)],
        Motion::Gravity(value) => vec![("Gravity", value)],
        Motion::Rotation { turned, at } => {
            shared.bindings.turned.set(Some(at));
            let seconds = shared.bindings.seconds.get().max(1.0 / 1000.0);
            let [pitch, yaw, roll] = turned.map(|n| n / seconds);
            let [tilt, _, lean] = at.to_euler_yxz_radians().map(|n| n as f32);
            vec![
                ("RotationRate", [pitch, yaw, roll]),
                ("PitchRate", [pitch, 0.0, 0.0]),
                ("YawRate", [yaw, 0.0, 0.0]),
                ("RollRate", [roll, 0.0, 0.0]),
                ("PitchTilt", [tilt, 0.0, 0.0]),
                ("RollTilt", [lean, 0.0, 0.0]),
                ("SpatialOrientation", [1.0; 3]),
            ]
        }
    };
    let passing = |name: &str| name.ends_with("Rate");
    say(shared, &said, passing);
}

/// Fingers or a trackpad pinched, or the trackpad was moved over: by how much.
pub(in crate::interface) fn moved(shared: &Shared, said: &[(&str, [f32; 3])]) {
    let seconds = shared.bindings.seconds.get().max(1.0 / 1000.0);
    let speeds: Vec<_> = said
        .iter()
        .map(|(name, by)| (*name, by.map(|n| n / seconds)))
        .collect();
    say(shared, &speeds, |_| true);
}

fn say(shared: &Shared, said: &[(&str, [f32; 3])], passing: impl Fn(&str) -> bool) {
    let all: Vec<Said> = said
        .iter()
        .map(|(name, value)| Said {
            key: key_number(shared, name),
            value: *value,
            passing: passing(name),
        })
        .collect();
    let mut open = true;
    for (_, actions) in contexts(shared).into_iter().rev() {
        if hear_said(shared, &all, &actions, open) {
            open = false;
        }
    }
}
