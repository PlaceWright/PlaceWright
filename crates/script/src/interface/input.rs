//! The keyboard and the mouse: what the host reported, how it reaches scripts through
//! `UserInputService`, and the functions bound to the render step.
//!
//! The host pushes [`InputEvent`]s at any time. They are delivered at the start of the
//! next frame, in order, before anything bound to the render step runs.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::LazyLock;

use rustc_hash::FxHashMap;

use mlua::{Function, Lua, Table, Value as LuaValue};
use placewright_core::input::{InputEvent, Key, MouseBehavior, MouseButton, PadButton};
use placewright_core::players::local_player;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_gui::{InputPhase, Response, INSET};

use super::devices::tell as tell_service;
use super::report::{number as number_of, object, shown, Objects, Report, Source};
use crate::runtime::call::{fail, missing, Args};
use crate::runtime::Shared;
use crate::values::{from_lua, script_type_name};

const SERVICE: &str = "UserInputService";

/// The methods that belong to one class only, and that class.
const CLASS_METHODS: [(&str, &str); 8] = [
    ("IsKeyDown", SERVICE),
    ("IsMouseButtonPressed", SERVICE),
    ("GetMouseDelta", SERVICE),
    ("GetMouseLocation", SERVICE),
    ("GetKeysPressed", SERVICE),
    ("GetMouseButtonsPressed", SERVICE),
    ("BindToRenderStep", "RunService"),
    ("UnbindFromRenderStep", "RunService"),
];

/// Whether the instance has a method that only some classes have: `None` if it is a
/// method of every instance. Two classes may each have a method of one name, as a
/// `Sound` and an `AnimationTrack` both have `Play`.
pub(crate) fn has_class_method(model: &DataModel, id: InstanceId, method: &str) -> Option<bool> {
    let classes = METHOD_CLASSES.get(method)?;
    let has = |class: &&str| model.is_a(id, class).unwrap_or(false);
    Some(classes.iter().any(has))
}

/// The classes that have each method some classes have. A script names one with every
/// call it makes, so the lists are gone through once and not for each.
static METHOD_CLASSES: LazyLock<FxHashMap<&str, Vec<&str>>> = LazyLock::new(|| {
    let all = CLASS_METHODS
        .iter()
        .chain(crate::playback::animation::METHODS.iter())
        .chain(crate::playback::effects::METHODS.iter())
        .chain(crate::playback::tween::METHODS.iter())
        .chain(crate::interface::gui::METHODS.iter())
        .chain(crate::instance::instance_methods::METHODS.iter())
        .chain(crate::instance::tree_methods::METHODS.iter())
        .chain(crate::world::terrain::METHODS.iter())
        .chain(crate::world::cells::METHODS.iter())
        .chain(crate::world::materials::METHODS.iter())
        .chain(crate::lighting::METHODS.iter())
        .chain(crate::remote::METHODS.iter())
        .chain(crate::runtime::log::METHODS.iter())
        .chain(crate::runtime::settings::METHODS.iter())
        .copied()
        .chain(crate::playback::sound::methods())
        .chain(crate::world::contacts::methods())
        .chain(crate::world::groups::methods())
        .chain(crate::world::joining::methods())
        .chain(crate::world::movers::methods())
        .chain(crate::world::parts::methods())
        .chain(crate::world::paths::methods())
        .chain(crate::world::queries::methods())
        .chain(crate::world::wires::methods())
        .chain(crate::characters::methods())
        .chain(crate::characters::wraps::WAITING)
        .chain(crate::characters::emotes::WAITING)
        .chain(crate::teleport::methods())
        .chain(crate::interface::methods())
        .chain(crate::camera::methods())
        .chain(crate::solid::methods());
    let mut classes: FxHashMap<&str, Vec<&str>> = FxHashMap::default();
    for (method, class) in all {
        classes.entry(method).or_default().push(class);
    }
    classes
});

/// A function bound to the render step.
struct Binding {
    /// Tells this binding from a later one of the same name.
    id: u64,
    name: String,
    priority: i64,
    function: Function,
}

/// The state of the keyboard and the mouse as scripts see it.
#[derive(Default)]
pub(crate) struct InputState {
    /// Reported by the host and not yet delivered.
    queue: RefCell<VecDeque<InputEvent>>,
    /// The keys held, in the order they went down, each with its `KeyCode` number.
    keys: RefCell<Vec<(Key, u32)>>,
    /// The buttons held, in the order they went down.
    buttons: RefCell<Vec<MouseButton>>,
    pub(super) position: Cell<[f32; 2]>,
    /// How far the mouse moved in the events of the current frame.
    delta: Cell<[f32; 2]>,
    pub(super) objects: Objects,
    bindings: RefCell<Vec<Binding>>,
    next_binding: Cell<u64>,
    /// The inputs in progress, as they were last told.
    running: RefCell<HashMap<Source, Report>>,
}

impl InputState {
    /// Whether a mouse button is held.
    pub(super) fn is_pressed(&self, button: MouseButton) -> bool {
        self.buttons.borrow().contains(&button)
    }

    /// Queues an event for the next frame.
    pub(crate) fn push(&self, event: InputEvent) {
        self.queue.borrow_mut().push_back(event);
    }

    /// Whether a key is held.
    pub(crate) fn is_held(&self, key: Key) -> bool {
        self.keys.borrow().iter().any(|(held, _)| *held == key)
    }

    /// Starts a frame: forgets the last one's movement, and says how many events are queued.
    pub(crate) fn begin_frame(&self) -> usize {
        self.delta.set([0.0; 2]);
        self.queue.borrow().len()
    }

    /// Takes the event that was queued first.
    pub(crate) fn next(&self) -> Option<InputEvent> {
        self.queue.borrow_mut().pop_front()
    }
}

/// The mouse behaviour scripts asked for.
pub(crate) fn mouse_behavior(shared: &Shared) -> MouseBehavior {
    if crate::interface::gui::frees_mouse(shared) {
        return MouseBehavior::Default;
    }
    let model = shared.model.borrow();
    model
        .service(SERVICE)
        .and_then(|service| model.read(service).item_name("MouseBehavior"))
        .and_then(|name| MouseBehavior::from_name(&name))
        .unwrap_or_default()
}

/// Whether scripts want the mouse pointer shown.
pub(crate) fn mouse_icon_enabled(shared: &Shared) -> bool {
    let model = shared.model.borrow();
    model
        .service(SERVICE)
        .is_none_or(|service| model.read(service).flag("MouseIconEnabled", true))
}

/// The image scripts want as the mouse pointer; empty for the usual one.
pub(crate) fn mouse_icon(shared: &Shared) -> String {
    let model = shared.model.borrow();
    let asked = model.service(SERVICE).map_or_else(String::new, |service| {
        model
            .read(service)
            .content_id("MouseIconContent")
            .to_string()
    });
    if asked.is_empty() && !crate::interface::gui::is_on_button(shared) {
        return super::mouse::icon(shared, &model).unwrap_or_default();
    }
    asked
}

/// Takes in what an input came to: the interface's objects are told of it, then the
/// actions and input contexts are asked, and then the service's signal is fired, which
/// says whether anyone took it. Returns the input's object and whether anyone did.
pub(super) fn take_in(
    shared: &Shared,
    report: Report,
    response: Response,
) -> Option<(InstanceId, bool)> {
    super::devices::used(shared, report.kind);
    super::bindings::note(shared, &report);
    let object = shown(shared, &report);
    let sunk = response.sunk;
    let fires = response.fires.clone();
    crate::interface::gui::tell(shared, response, object);
    super::buttons::heard(shared, &fires, &report, object);
    let taken = super::actions::offer(shared, &report, object, sunk) || sunk;
    let object = object?;
    let args = [Value::Instance(Some(object)), Value::Bool(taken)];
    tell_service(shared, report.signal(), &args);
    Some((object, taken))
}

/// The input that is in progress for a source, as it was last told.
impl InputState {
    pub(super) fn held_report(&self, source: Source) -> Option<Report> {
        self.running.borrow().get(&source).copied()
    }
}

/// The object that tells of the pointer coming onto a GUI object, or leaving one.
pub(crate) fn pointer_object(shared: &Shared, phase: InputPhase) -> Option<InstanceId> {
    let (source, state) = match phase {
        InputPhase::Begin => (Source::Came, "Begin"),
        InputPhase::Change => (Source::Movement, "Change"),
        InputPhase::End => (Source::Went, "End"),
    };
    let report = Report {
        source,
        kind: "MouseMovement",
        state,
        key_code: 0,
        position: screen(shared.input.position.get()),
        delta: [0.0; 3],
    };
    shown(shared, &report)
}

/// A place in the window as an `InputObject` tells it: from below the top bar.
pub(super) fn screen(position: [f32; 2]) -> [f32; 3] {
    [position[0], position[1] - INSET, 0.0]
}

fn key_report(key: Key, number: u32, began: bool) -> Report {
    Report {
        source: Source::Key(key),
        kind: "Keyboard",
        state: if began { "Begin" } else { "End" },
        key_code: number,
        position: [0.0; 3],
        delta: [0.0; 3],
    }
}

fn button_report(shared: &Shared, button: MouseButton, began: bool) -> Report {
    Report {
        source: Source::Button(button),
        kind: button.name(),
        state: if began { "Begin" } else { "End" },
        key_code: 0,
        position: screen(shared.input.position.get()),
        delta: [0.0; 3],
    }
}

/// Asks for a jump, if there is a character to jump.
pub(super) fn ask_to_jump(shared: &Shared) {
    // Without a player nobody says whose the keyboard is.
    let model = shared.model.borrow();
    let alone = local_player(&model).is_none();
    let has = alone || super::devices::local_character(&model).is_some();
    drop(model);
    if has {
        tell_service(shared, "JumpRequest", &[]);
    }
}

/// Delivers one event: updates what is held and where the mouse is, and tells scripts.
pub(crate) fn deliver(shared: &Shared, event: InputEvent) {
    let input = &shared.input;
    match event {
        InputEvent::Touch {
            id,
            phase,
            position,
        } => {
            super::gui::refresh(shared);
            return super::touch::deliver(shared, id, phase, position);
        }
        InputEvent::PadButton { .. }
        | InputEvent::PadStick { .. }
        | InputEvent::PadConnected { .. }
        | InputEvent::PadDisconnected(_)
        | InputEvent::Motion(_)
        | InputEvent::ScreenKeyboard(_)
        | InputEvent::Devices(_) => return deliver_other(shared, event),
        InputEvent::Trackpad { pan, pinch } => {
            return pointer_action(shared, 0.0, pan, pinch, false);
        }
        InputEvent::MouseMove { position, .. } => {
            super::cursor::mouse_moved(shared);
            input.position.set(position);
        }
        _ => {}
    }
    let event = match event {
        InputEvent::MouseMove { position, delta } => {
            let by = sensitivity(shared);
            InputEvent::MouseMove {
                position,
                delta: delta.map(|n| n * by),
            }
        }
        other => other,
    };
    let chosen = super::navigation::take(shared, event);
    let response = chosen.unwrap_or_else(|| crate::interface::gui::take(shared, event));
    let response = super::handles::take(shared, event, response);
    let sunk = response.sunk;
    let mut took = sunk;
    match event {
        InputEvent::KeyDown(key) => {
            if input.is_held(key) {
                // It repeats, which only typing heeds.
                crate::interface::gui::tell(shared, response, None);
                return;
            }
            let number = super::report::key_number(shared, key.name());
            input.keys.borrow_mut().push((key, number));
            took = begin(shared, key_report(key, number, true), response);
            if key == Key::Space && !sunk {
                ask_to_jump(shared);
            }
        }
        InputEvent::KeyUp(key) => {
            let found = input.keys.borrow().iter().position(|(k, _)| *k == key);
            let Some(index) = found else {
                return;
            };
            let (_, number) = input.keys.borrow_mut().remove(index);
            begin(shared, key_report(key, number, false), response);
        }
        InputEvent::Text(_) => crate::interface::gui::tell(shared, response, None),
        InputEvent::MouseButtonDown(button) => {
            if input.buttons.borrow().contains(&button) {
                return;
            }
            input.buttons.borrow_mut().push(button);
            took = begin(shared, button_report(shared, button, true), response);
        }
        InputEvent::MouseButtonUp(button) => {
            let found = input.buttons.borrow().iter().position(|b| *b == button);
            let Some(index) = found else {
                return;
            };
            input.buttons.borrow_mut().remove(index);
            begin(shared, button_report(shared, button, false), response);
        }
        InputEvent::MouseMove { position, delta } => {
            let moved = input.delta.get();
            input.delta.set([moved[0] + delta[0], moved[1] + delta[1]]);
            let report = Report {
                source: Source::Movement,
                kind: "MouseMovement",
                state: "Change",
                key_code: 0,
                position: screen(position),
                delta: [delta[0], delta[1], 0.0],
            };
            took = begin(shared, report, response);
        }
        InputEvent::MouseWheel(turn) => {
            let [x, y, _] = screen(input.position.get());
            let report = Report {
                source: Source::Wheel,
                kind: "MouseWheel",
                state: "Change",
                key_code: 0,
                position: [x, y, turn],
                delta: [0.0; 3],
            };
            took = begin(shared, report, response);
            pointer_action(shared, turn, [0.0; 2], 0.0, took);
        }
        InputEvent::FocusLost | InputEvent::Menu(true) => {
            crate::interface::gui::tell(shared, response, None);
            super::touch::release(shared);
            let keys = std::mem::take(&mut *input.keys.borrow_mut());
            for (key, number) in keys {
                let ended = key_report(key, number, false);
                begin(shared, ended, Response::default());
            }
            let buttons = std::mem::take(&mut *input.buttons.borrow_mut());
            for button in buttons {
                let ended = button_report(shared, button, false);
                begin(shared, ended, Response::default());
            }
            if event == InputEvent::FocusLost {
                tell_service(shared, "WindowFocusReleased", &[]);
            } else {
                super::devices::let_go(shared, &mut |report| {
                    begin(shared, report, Response::default());
                });
                super::navigation::menu(shared, true);
            }
        }
        InputEvent::Menu(false) => super::navigation::menu(shared, false),
        InputEvent::Fullscreen(is) => crate::runtime::settings::fullscreen(shared, is),
        InputEvent::FocusGained => tell_service(shared, "WindowFocused", &[]),
        _ => {}
    }
    super::mouse::heard(shared, event, took);
}

/// Takes in a report and remembers it for as long as it is in progress. Says whether
/// anyone took it.
fn begin(shared: &Shared, report: Report, response: Response) -> bool {
    {
        let mut running = shared.input.running.borrow_mut();
        if report.is_over() {
            running.remove(&report.source);
        } else if report.state == "Begin" {
            running.insert(report.source, report);
        }
    }
    let sunk = response.sunk;
    take_in(shared, report, response).map_or(sunk, |(_, taken)| taken)
}

/// Delivers an event of a gamepad, a sensor or the on-screen keyboard, or a change of
/// what there is.
fn deliver_other(shared: &Shared, event: InputEvent) {
    let mut chosen = super::navigation::take(shared, event);
    super::devices::deliver(shared, event, &mut |report| {
        let response = chosen.take().unwrap_or_default();
        let sunk = response.sunk;
        begin(shared, report, response);
        let jumps = matches!(report.source, Source::PadButton(_, PadButton::A));
        if jumps && report.state == "Begin" && !sunk {
            ask_to_jump(shared);
        }
    });
    if let Some(left) = chosen {
        // The device had nothing new to say, and the interface did.
        crate::interface::gui::tell(shared, left, None);
    }
}

/// Tells of the wheel, and of two fingers on a trackpad.
fn pointer_action(shared: &Shared, wheel: f32, pan: [f32; 2], pinch: f32, processed: bool) {
    if pan != [0.0; 2] || pinch != 0.0 {
        let said = [
            ("TrackpadPan", [pan[0], pan[1], 0.0]),
            ("TrackpadPinch", [pinch, 0.0, 0.0]),
        ];
        super::bindings::moved(shared, &said);
    }
    let args = [
        Value::Number(f64::from(wheel)),
        Value::Vector2(pan),
        Value::Number(f64::from(pinch)),
        Value::Bool(processed),
    ];
    tell_service(shared, "PointerAction", &args);
}

/// How much scripts want of the mouse's movement.
fn sensitivity(shared: &Shared) -> f32 {
    let model = shared.model.borrow();
    model.service(SERVICE).map_or(1.0, |service| {
        let given = model.read(service).number("MouseDeltaSensitivity", 1.0);
        given.clamp(0.0, 10.0)
    })
}

/// Calls every function bound to the render step, lowest priority number first and,
/// among equals, the one bound first. One that an earlier one unbound is skipped.
pub(crate) fn run_render_bindings(shared: &Rc<Shared>, lua: &Lua, dt: f64) {
    let mut order: Vec<(i64, u64, Function)> = shared
        .input
        .bindings
        .borrow()
        .iter()
        .map(|binding| (binding.priority, binding.id, binding.function.clone()))
        .collect();
    order.sort_by_key(|(priority, id, _)| (*priority, *id));
    for (_, id, function) in order {
        shared.in_turn(lua, move |shared, lua| {
            let bound = shared.input.bindings.borrow().iter().any(|b| b.id == id);
            if bound {
                shared.call_in_thread(lua, &function, &[Value::Number(dt)]);
            }
        });
    }
}

/// The number of the item of `enum_name` given as argument 1, if it is one.
fn item_argument(args: &Args, enum_name: &str) -> mlua::Result<Option<u32>> {
    if args.get(1).is_nil() {
        return missing(1);
    }
    Ok(match from_lua(args.get(1)) {
        Ok(Value::Enum(item)) if &*item.enum_name == enum_name => Some(item.value),
        _ => None,
    })
}

fn objects(lua: &Lua, shared: &Shared, sources: Vec<Source>) -> mlua::Result<LuaValue> {
    let table = lua.create_table()?;
    for source in sources {
        if let Some(id) = object(shared, source) {
            table.raw_push(shared.instance(lua, id)?)?;
        }
    }
    Ok(LuaValue::Table(table))
}

/// Adds the methods of `UserInputService` and the render step methods of `RunService`
/// to the method table the glue wraps.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;
    let method = |name: &'static str,
                  class: &'static str,
                  f: fn(&Lua, &Rc<Shared>, &Args) -> mlua::Result<LuaValue>| {
        let s = shared.clone();
        let function = crate::runtime::call::guard(lua, name, move |lua, args| {
            args.this_of(&s, class)?;
            f(lua, &s, &args)
        })?;
        methods.raw_set(name, function)
    };

    method("IsKeyDown", SERVICE, |_, s, args| {
        let number = item_argument(args, "KeyCode")?;
        let keys = s.input.keys.borrow();
        let down = number.is_some_and(|n| keys.iter().any(|(_, held)| *held == n));
        Ok(LuaValue::Boolean(down))
    })?;
    method("IsMouseButtonPressed", SERVICE, |_, s, args| {
        let number = item_argument(args, "UserInputType")?;
        let model = s.model.borrow();
        let buttons = s.input.buttons.borrow();
        let pressed = number.is_some_and(|n| {
            buttons
                .iter()
                .any(|b| number_of(&model, "UserInputType", b.name()) == Some(n))
        });
        Ok(LuaValue::Boolean(pressed))
    })?;
    method("GetMouseDelta", SERVICE, |lua, s, _| {
        // Movement counts only while the mouse is locked.
        let delta = match mouse_behavior(s) {
            MouseBehavior::Default => [0.0; 2],
            _ => s.input.delta.get(),
        };
        s.to_lua(lua, &Value::Vector2(delta))
    })?;
    method("GetMouseLocation", SERVICE, |lua, s, _| {
        s.to_lua(lua, &Value::Vector2(s.input.position.get()))
    })?;
    method("GetKeysPressed", SERVICE, |lua, s, _| {
        let keys: Vec<Source> = s
            .input
            .keys
            .borrow()
            .iter()
            .map(|(k, _)| Source::Key(*k))
            .collect();
        objects(lua, s, keys)
    })?;
    method("GetMouseButtonsPressed", SERVICE, |lua, s, _| {
        let buttons = s
            .input
            .buttons
            .borrow()
            .iter()
            .map(|b| Source::Button(*b))
            .collect();
        objects(lua, s, buttons)
    })?;

    method("BindToRenderStep", "RunService", |_, s, args| {
        let name = args.string(1)?;
        let priority = match args.get(2) {
            LuaValue::Integer(_) | LuaValue::Number(_) => args.number(2)? as i64,
            LuaValue::Nil => return missing(2),
            other => {
                let given = match from_lua(other) {
                    Ok(Value::Enum(item)) => item.enum_name.to_string(),
                    _ => script_type_name(other),
                };
                return fail(format!("Unable to cast {given} to int"));
            }
        };
        let function = args.function(3)?;
        let id = s.input.next_binding.get();
        s.input.next_binding.set(id + 1);
        let mut bindings = s.input.bindings.borrow_mut();
        bindings.retain(|binding| binding.name != name);
        bindings.push(Binding {
            id,
            name,
            priority,
            function,
        });
        Ok(LuaValue::Nil)
    })?;
    method("UnbindFromRenderStep", "RunService", |_, s, args| {
        let name = args.string(1)?;
        s.input.bindings.borrow_mut().retain(|b| b.name != name);
        Ok(LuaValue::Nil)
    })
}
