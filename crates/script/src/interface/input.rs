//! The keyboard and the mouse: what the host reported, how it reaches scripts through
//! `UserInputService`, and the functions bound to the render step.
//!
//! The host pushes [`InputEvent`]s at any time. They are delivered at the start of the
//! next frame, in order, before anything bound to the render step runs.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use mlua::{Function, Lua, Table, Value as LuaValue};
use placewright_core::input::{InputEvent, Key, MouseBehavior, MouseButton};
use placewright_core::{DataModel, EnumKey, InstanceId, Signal, Value};
use placewright_gui::{InputPhase, Response, INSET};

use crate::runtime::call::{fail, Args};
use crate::runtime::signal::flush_if_immediate;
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
    let mut classes = CLASS_METHODS
        .iter()
        .chain(crate::characters::humanoid::METHODS.iter())
        .chain(crate::playback::animation::METHODS.iter())
        .chain(crate::characters::players::METHODS.iter())
        .chain(crate::world::raycast::METHODS.iter())
        .chain(crate::playback::sound::METHODS.iter())
        .chain(crate::playback::effects::METHODS.iter())
        .chain(crate::playback::tween::METHODS.iter())
        .chain(crate::interface::gui::METHODS.iter())
        .chain(crate::instance::instance_methods::METHODS.iter())
        .chain(crate::world::terrain::METHODS.iter())
        .chain(crate::world::materials::METHODS.iter())
        .filter(|(name, _)| *name == method)
        .map(|(_, class)| *class)
        .peekable();
    classes.peek()?;
    Some(classes.any(|class| model.is_a(id, class).unwrap_or(false)))
}

/// What an `InputObject` stands for. There is one object for each.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Source {
    Key(Key),
    Button(MouseButton),
    Movement,
    Wheel,
    /// The pointer coming onto a GUI object, and leaving it.
    Came,
    Went,
}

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
    position: Cell<[f32; 2]>,
    /// How far the mouse moved in the events of the current frame.
    delta: Cell<[f32; 2]>,
    objects: RefCell<HashMap<Source, InstanceId>>,
    bindings: RefCell<Vec<Binding>>,
    next_binding: Cell<u64>,
}

impl InputState {
    /// Queues an event for the next frame.
    pub(crate) fn push(&self, event: InputEvent) {
        self.queue.borrow_mut().push_back(event);
    }

    /// Whether a key is held.
    pub(crate) fn is_held(&self, key: Key) -> bool {
        self.keys.borrow().iter().any(|(held, _)| *held == key)
    }

    /// Starts a frame: takes the queued events and forgets the last frame's movement.
    pub(crate) fn begin_frame(&self) -> VecDeque<InputEvent> {
        self.delta.set([0.0; 2]);
        std::mem::take(&mut *self.queue.borrow_mut())
    }
}

fn enum_number(model: &DataModel, enum_name: &str, item: &str) -> Option<u32> {
    model
        .class_db()
        .enum_item(enum_name, EnumKey::Name(item))
        .map(|item| item.value)
}

/// The mouse behaviour scripts asked for.
pub(crate) fn mouse_behavior(shared: &Shared) -> MouseBehavior {
    if crate::interface::gui::frees_mouse(shared) {
        return MouseBehavior::Default;
    }
    let model = shared.model.borrow();
    let value = model
        .service(SERVICE)
        .and_then(|service| model.get(service, "MouseBehavior").ok());
    let Some(Value::Enum(item)) = value else {
        return MouseBehavior::Default;
    };
    model
        .class_db()
        .enum_item(&item.enum_name, EnumKey::Number(item.value))
        .and_then(|found| MouseBehavior::from_name(&found.name))
        .unwrap_or_default()
}

/// Whether scripts want the mouse pointer shown.
pub(crate) fn mouse_icon_enabled(shared: &Shared) -> bool {
    let model = shared.model.borrow();
    let value = model
        .service(SERVICE)
        .and_then(|service| model.get(service, "MouseIconEnabled").ok());
    value != Some(Value::Bool(false))
}

/// The image scripts want as the mouse pointer; empty for the usual one.
pub(crate) fn mouse_icon(shared: &Shared) -> String {
    let model = shared.model.borrow();
    let value = model
        .service(SERVICE)
        .and_then(|service| model.get(service, "MouseIcon").ok());
    match value {
        Some(Value::Content(Some(name))) => name.to_string(),
        Some(Value::String(name)) => name.to_string(),
        _ => String::new(),
    }
}

/// What one `InputObject` holds after an event.
struct Report {
    source: Source,
    /// The `UserInputType` item.
    kind: &'static str,
    /// The `UserInputState` item.
    state: &'static str,
    key_code: u32,
    position: [f32; 3],
    delta: [f32; 3],
    /// The signal of the service that carries it.
    signal: &'static str,
}

/// The object for a source, made on first use. `None` if the class data has no
/// `InputObject`.
fn object(shared: &Shared, source: Source) -> Option<InstanceId> {
    if let Some(id) = shared.input.objects.borrow().get(&source) {
        return Some(*id);
    }
    let id = shared
        .model
        .borrow_mut()
        .create_unchecked("InputObject")
        .ok()?;
    shared.input.objects.borrow_mut().insert(source, id);
    Some(id)
}

/// Updates the object of the report's source and returns it with the service.
fn shown(shared: &Shared, report: &Report) -> Option<(InstanceId, Option<InstanceId>)> {
    let object = object(shared, report.source)?;
    let service = {
        let mut model = shared.model.borrow_mut();
        let kind = enum_number(&model, "UserInputType", report.kind);
        let state = enum_number(&model, "UserInputState", report.state);
        let mut set = |name: &str, value: Value| {
            // A class data without the property simply does not show it.
            let _ = model.set(object, name, value);
        };
        set("KeyCode", Value::enum_item("KeyCode", report.key_code));
        if let Some(kind) = kind {
            set("UserInputType", Value::enum_item("UserInputType", kind));
        }
        set("Position", Value::Vector3(report.position));
        set("Delta", Value::Vector3(report.delta));
        if let Some(state) = state {
            set("UserInputState", Value::enum_item("UserInputState", state));
        }
        model.service(SERVICE)
    };
    flush_if_immediate(shared);
    Some((object, service))
}

/// Tells the interface's objects of an input, and then fires the service's signal, which
/// says whether the interface took it.
fn report(shared: &Shared, report: Report, response: Response) {
    let found = shown(shared, &report);
    let sunk = response.sunk;
    crate::interface::gui::tell(shared, response, found.map(|(object, _)| object));
    if let Some((object, Some(service))) = found {
        let args = [Value::Instance(Some(object)), Value::Bool(sunk)];
        fire(shared, service, report.signal, &args);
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
        signal: "",
    };
    shown(shared, &report).map(|(object, _)| object)
}

fn fire(shared: &Shared, service: InstanceId, signal: &str, args: &[Value]) {
    let fired = shared
        .model
        .borrow_mut()
        .fire(service, &Signal::named(signal), args);
    if fired.is_ok() {
        flush_if_immediate(shared);
    }
}

fn fire_plain(shared: &Shared, signal: &str) {
    let service = shared.model.borrow().service(SERVICE);
    if let Some(service) = service {
        fire(shared, service, signal, &[]);
    }
}

/// A place in the window as an `InputObject` tells it: from below the top bar.
fn screen(position: [f32; 2]) -> [f32; 3] {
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
        signal: if began { "InputBegan" } else { "InputEnded" },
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
        signal: if began { "InputBegan" } else { "InputEnded" },
    }
}

/// Delivers one event: updates what is held and where the mouse is, and tells scripts.
pub(crate) fn deliver(shared: &Shared, event: InputEvent) {
    let input = &shared.input;
    if let InputEvent::MouseMove { position, .. } = event {
        input.position.set(position);
    }
    let response = crate::interface::gui::take(shared, event);
    let sunk = response.sunk;
    match event {
        InputEvent::KeyDown(key) => {
            if input.is_held(key) {
                // It repeats, which only typing heeds.
                crate::interface::gui::tell(shared, response, None);
                return;
            }
            let number = enum_number(&shared.model.borrow(), "KeyCode", key.name()).unwrap_or(0);
            input.keys.borrow_mut().push((key, number));
            report(shared, key_report(key, number, true), response);
            if key == Key::Space && !sunk {
                fire_plain(shared, "JumpRequest");
            }
        }
        InputEvent::KeyUp(key) => {
            let found = input.keys.borrow().iter().position(|(k, _)| *k == key);
            if let Some(index) = found {
                let (_, number) = input.keys.borrow_mut().remove(index);
                report(shared, key_report(key, number, false), response);
            }
        }
        InputEvent::Text(_) => crate::interface::gui::tell(shared, response, None),
        InputEvent::MouseButtonDown(button) => {
            if input.buttons.borrow().contains(&button) {
                return;
            }
            input.buttons.borrow_mut().push(button);
            report(shared, button_report(shared, button, true), response);
        }
        InputEvent::MouseButtonUp(button) => {
            let found = input.buttons.borrow().iter().position(|b| *b == button);
            if let Some(index) = found {
                input.buttons.borrow_mut().remove(index);
                report(shared, button_report(shared, button, false), response);
            }
        }
        InputEvent::MouseMove { position, delta } => {
            let moved = input.delta.get();
            input.delta.set([moved[0] + delta[0], moved[1] + delta[1]]);
            report(
                shared,
                Report {
                    source: Source::Movement,
                    kind: "MouseMovement",
                    state: "Change",
                    key_code: 0,
                    position: screen(position),
                    delta: [delta[0], delta[1], 0.0],
                    signal: "InputChanged",
                },
                response,
            );
        }
        InputEvent::MouseWheel(turn) => {
            let [x, y, _] = screen(input.position.get());
            report(
                shared,
                Report {
                    source: Source::Wheel,
                    kind: "MouseWheel",
                    state: "Change",
                    key_code: 0,
                    position: [x, y, turn],
                    delta: [0.0; 3],
                    signal: "InputChanged",
                },
                response,
            );
        }
        InputEvent::FocusLost => {
            crate::interface::gui::tell(shared, response, None);
            let keys = std::mem::take(&mut *input.keys.borrow_mut());
            for (key, number) in keys {
                report(shared, key_report(key, number, false), Response::default());
            }
            let buttons = std::mem::take(&mut *input.buttons.borrow_mut());
            for button in buttons {
                let ended = button_report(shared, button, false);
                report(shared, ended, Response::default());
            }
            fire_plain(shared, "WindowFocusReleased");
        }
        InputEvent::FocusGained => fire_plain(shared, "WindowFocused"),
    }
}

/// Calls every function bound to the render step, lowest priority number first and,
/// among equals, the one bound first. One that an earlier one unbound is skipped.
pub(crate) fn run_render_bindings(shared: &Shared, lua: &Lua, dt: f64) {
    let mut order: Vec<(i64, u64, Function)> = shared
        .input
        .bindings
        .borrow()
        .iter()
        .map(|binding| (binding.priority, binding.id, binding.function.clone()))
        .collect();
    order.sort_by_key(|(priority, id, _)| (*priority, *id));
    for (_, id, function) in order {
        let bound = shared.input.bindings.borrow().iter().any(|b| b.id == id);
        if bound {
            shared.call_in_thread(lua, &function, &[Value::Number(dt)]);
        }
    }
}

/// The instance a method of `class` was called on.
fn this(shared: &Shared, args: &Args, class: &str, method: &str) -> mlua::Result<InstanceId> {
    let id = args.this()?;
    if shared.model.borrow().is_a(id, class).unwrap_or(false) {
        Ok(id)
    } else {
        fail(format!(
            "Expected ':' not '.' calling member function {method}"
        ))
    }
}

/// The number of the item of `enum_name` given as argument 1, if it is one.
fn item_argument(args: &Args, enum_name: &str) -> mlua::Result<Option<u32>> {
    if args.get(1).is_nil() {
        return fail("Argument 1 missing or nil");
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
            this(&s, &args, class, name)?;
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
                .any(|b| enum_number(&model, "UserInputType", b.name()) == Some(n))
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
            LuaValue::Nil => return fail("Argument 2 missing or nil"),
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
