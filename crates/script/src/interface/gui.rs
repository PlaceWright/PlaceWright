//! The interface as scripts see it: the signals and methods of GUI objects, the layout
//! kept up to date for what they read, and the input it takes before the game does.
//! What is laid out where is worked out in `placewright-gui`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::input::{InputEvent, Key, MouseButton};
use placewright_core::value::vector::length;
use placewright_core::world::Filter;
use placewright_core::{DataModel, InstanceId, Signal, Value};
use placewright_gui::{Blocked, Camera, Carries, Fire, Gui, Held, Response, Turn, View, INSET};
use placewright_text::{Face, Request};

use crate::runtime::call::Args;
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::Shared;
use crate::values::from_lua;

/// The signals of GUI objects, by class.
pub(crate) const SIGNALS: &[(&str, &[&str])] = &[
    (
        "GuiObject",
        &[
            "InputBegan",
            "InputChanged",
            "InputEnded",
            "MouseEnter",
            "MouseLeave",
            "MouseMoved",
            "MouseWheelForward",
            "MouseWheelBackward",
        ],
    ),
    (
        "GuiButton",
        &[
            "Activated",
            "MouseButton1Click",
            "MouseButton1Down",
            "MouseButton1Up",
            "MouseButton2Click",
            "MouseButton2Down",
            "MouseButton2Up",
        ],
    ),
    ("TextBox", &["Focused", "FocusLost"]),
    ("UIPageLayout", &["PageEnter", "PageLeave", "Stopped"]),
    (
        "UserInputService",
        &["TextBoxFocused", "TextBoxFocusReleased"],
    ),
];

/// The methods this module adds, and the class each belongs to.
pub(crate) const METHODS: [(&str, &str); 15] = [
    ("CaptureFocus", "TextBox"),
    ("ReleaseFocus", "TextBox"),
    ("IsFocused", "TextBox"),
    ("Next", "UIPageLayout"),
    ("Previous", "UIPageLayout"),
    ("JumpTo", "UIPageLayout"),
    ("JumpToIndex", "UIPageLayout"),
    ("GetGuiObjectsAtPosition", "BasePlayerGui"),
    ("SetCoreGuiEnabled", "StarterGui"),
    ("GetCoreGuiEnabled", "StarterGui"),
    ("SetCore", "StarterGui"),
    ("GetGuiInset", "GuiService"),
    ("GetFocusedTextBox", "UserInputService"),
    ("GetTextSize", "TextService"),
    ("ApplyLayout", "UIGridStyleLayout"),
];

/// How far into the world the pointer reaches, in studs.
const REACH: f32 = 2_000.0;

/// The number of `CoreGuiType.All`.
const ALL_CORE: u32 = 4;

/// The interface of the local player, if this runtime has one.
#[derive(Default)]
pub(crate) struct GuiState {
    pub(crate) gui: RefCell<Gui>,
    /// The core interfaces scripts turned off, a bit for each `CoreGuiType`.
    core_off: Cell<u32>,
}

/// The properties that are worked out by laying out.
pub(crate) fn is_worked_out(property: &str) -> bool {
    matches!(
        property,
        "AbsolutePosition"
            | "AbsoluteSize"
            | "AbsoluteRotation"
            | "AbsoluteCanvasSize"
            | "AbsoluteWindowSize"
            | "AbsoluteContentSize"
            | "AbsoluteCellSize"
            | "AbsoluteCellCount"
            | "TextBounds"
            | "TextFits"
            | "ContentText"
            | "CurrentPage"
            | "CanvasPosition"
    )
}

fn view(shared: &Shared) -> View {
    let camera = crate::world::camera::view(shared);
    let size = camera.and_then(|camera| {
        match shared
            .model
            .borrow()
            .get(camera.instance, "ViewportSize")
            .ok()?
        {
            Value::Vector2(size) => Some(size),
            _ => None,
        }
    });
    View {
        size: size.unwrap_or_default(),
        camera: camera.map(|camera| Camera {
            cframe: camera.cframe,
            field_of_view: camera.field_of_view,
            parallel: camera.parallel,
            takes_in: camera.takes_in,
        }),
    }
}

/// Shows a player's interfaces from now on.
pub(crate) fn attach(shared: &Shared, player: InstanceId) {
    let mut gui = shared.gui.gui.borrow_mut();
    if !gui.is_attached() {
        gui.attach(&mut shared.model.borrow_mut(), player);
    }
}

/// Lays out what changed since it was last laid out.
pub(crate) fn refresh(shared: &Shared) {
    // It is held only while it works, and nothing it does runs a script.
    let Ok(mut gui) = shared.gui.gui.try_borrow_mut() else {
        return;
    };
    if gui.is_attached() {
        let view = view(shared);
        gui.refresh(&mut shared.model.borrow_mut(), &view);
    }
}

/// How far along a ray the world stands in the pointer's way. The tree is on loan to
/// the interface while it asks.
fn blocked(shared: &Shared, from: [f32; 3], direction: [f32; 3]) -> Option<f32> {
    let length = length(direction);
    let direction = direction.map(|n| n * REACH / length.max(f32::MIN_POSITIVE));
    let world = shared.world.host()?;
    let hit = world.cast_as_last_seen(from, direction, &Filter::past(&|_| false, true))?;
    Some(hit.distance / length)
}

/// Fires what the interface said to, with the `InputObject` of what is being delivered.
/// The objects for the pointer coming and going are made by `crate::interface::input`.
fn fire_all(shared: &Shared, fires: Vec<Fire>, input: Option<InstanceId>) {
    for Fire {
        target,
        signal,
        carries,
    } in fires
    {
        let args = match carries {
            Carries::Nothing => Vec::new(),
            Carries::Input => vec![Value::Instance(input)],
            Carries::Pointer(phase) => {
                vec![Value::Instance(crate::interface::input::pointer_object(
                    shared, phase,
                ))]
            }
            Carries::Point([x, y]) => {
                vec![Value::Number(f64::from(x)), Value::Number(f64::from(y))]
            }
            Carries::Activated => vec![Value::Instance(input), Value::Int(1)],
            Carries::Left { entered } => vec![Value::Bool(entered), Value::Instance(input)],
            Carries::Instance(page) => vec![Value::Instance(Some(page))],
        };
        let service = match signal {
            "Focused" => Some("TextBoxFocused"),
            "FocusLost" => Some("TextBoxFocusReleased"),
            _ => None,
        };
        {
            let mut model = shared.model.borrow_mut();
            let _ = model.fire(target, &Signal::named(signal), &args);
            if let (Some(signal), Some(id)) = (service, model.service("UserInputService")) {
                let boxed = [Value::Instance(Some(target))];
                let _ = model.fire(id, &Signal::named(signal), &boxed);
            }
        }
        flush_if_immediate(shared);
    }
}

/// Lends the interface, laid out as it is now, and the tree.
pub(super) fn with<T: Default>(
    shared: &Shared,
    ask: impl FnOnce(&mut Gui, &mut DataModel, Blocked) -> T,
) -> T {
    let mut gui = shared.gui.gui.borrow_mut();
    if !gui.is_attached() {
        return T::default();
    }
    let blocked = |from: [f32; 3], direction: [f32; 3]| blocked(shared, from, direction);
    ask(&mut gui, &mut shared.model.borrow_mut(), &blocked)
}

/// Whether the pointer is on a button.
pub(super) fn is_on_button(shared: &Shared) -> bool {
    let gui = shared.gui.gui.try_borrow();
    gui.is_ok_and(|gui| gui.is_on_button())
}

/// What the interface makes of an event before the game sees it.
pub(crate) fn take(shared: &Shared, event: InputEvent) -> Response {
    refresh(shared);
    let mut gui = shared.gui.gui.borrow_mut();
    if !gui.is_attached() {
        return Response::default();
    }
    let blocked = |from: [f32; 3], direction: [f32; 3]| blocked(shared, from, direction);
    let mut model = shared.model.borrow_mut();
    let held = |keys: [Key; 2]| keys.into_iter().any(|key| shared.input.is_held(key));
    let shift = held([Key::LeftShift, Key::RightShift]);
    match event {
        InputEvent::MouseMove { position, .. } => gui.pointer_moved(&mut model, position, &blocked),
        InputEvent::MouseButtonDown(button) => gui.button_down(&mut model, button, shift, &blocked),
        InputEvent::MouseButtonUp(button) => gui.button_up(button, &blocked),
        InputEvent::MouseWheel(turned) => gui.wheel(&mut model, turned, &blocked),
        InputEvent::KeyDown(key) if gui.focused().is_some() => {
            let control = held([Key::LeftControl, Key::RightControl])
                || held([Key::LeftSuper, Key::RightSuper]);
            Response {
                fires: gui.type_key(&mut model, key, Held { shift, control }),
                sunk: true,
            }
        }
        InputEvent::Text(letter) if !letter.is_control() => Response {
            fires: Vec::new(),
            sunk: gui.type_text(&mut model, letter.encode_utf8(&mut [0; 4])),
        },
        InputEvent::FocusLost | InputEvent::Menu(true) => {
            let mut fires = gui.release(false);
            for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
                fires.extend(gui.button_up(button, &|_, _| None).fires);
            }
            fires.extend(gui.pointer_gone());
            Response { fires, sunk: false }
        }
        _ => Response::default(),
    }
}

/// Whether a finger that taps there, in pixels, begins to type in a text box.
pub(crate) fn text_box_at(shared: &Shared, pixel: [f32; 2]) -> bool {
    refresh(shared);
    with(shared, |gui, model, blocked| {
        let (reached, _) = gui.pressed_at(pixel, blocked);
        reached.last().is_some_and(|id| {
            model.is_a(*id, "TextBox") == Ok(true) && model.read(*id).flag("TextEditable", true)
        })
    })
}

/// Whether the player is typing in a text box.
pub(crate) fn is_typing(shared: &Shared) -> bool {
    shared.gui.gui.borrow().focused().is_some()
}

/// Tells scripts what the interface made of an event.
pub(crate) fn tell(shared: &Shared, response: Response, input: Option<InstanceId>) {
    fire_all(shared, response.fires, input);
}

/// Moves on what moves by itself, lays everything out, and tells of what is now under
/// the pointer. The host draws after it.
pub(crate) fn frame(shared: &Shared, seconds: f64) {
    if !shared.gui.gui.borrow().is_attached() {
        return;
    }
    let moved = shared.gui.gui.borrow_mut().advance(seconds as f32);
    with(shared, |gui, model, _| gui.glide(model, seconds as f32));
    refresh(shared);
    let blocked = |from: [f32; 3], direction: [f32; 3]| blocked(shared, from, direction);
    let crossed = shared.gui.gui.borrow_mut().look_again(&blocked);
    fire_all(shared, moved, None);
    fire_all(shared, crossed, None);
}

/// Whether a button that wants the mouse free is showing.
pub(crate) fn frees_mouse(shared: &Shared) -> bool {
    let gui = shared.gui.gui.try_borrow_mut();
    gui.is_ok_and(|mut gui| gui.is_attached() && gui.frees_mouse())
}

fn turn(shared: &Shared, args: &Args, to: Turn) -> mlua::Result<LuaValue> {
    let layout = args.this()?;
    refresh(shared);
    let fires = {
        let mut gui = shared.gui.gui.borrow_mut();
        gui.turn_page(&mut shared.model.borrow_mut(), layout, to)
    };
    fire_all(shared, fires, None);
    Ok(LuaValue::Nil)
}

/// The bit of the `CoreGuiType` given as argument 1, and all of them for `All`.
fn core_bits(args: &Args) -> mlua::Result<u32> {
    match from_lua(args.get(1)) {
        Ok(Value::Enum(item)) if &*item.enum_name == "CoreGuiType" => {
            Ok(if item.value == ALL_CORE {
                u32::MAX
            } else {
                1 << item.value.min(31)
            })
        }
        _ => args.bad(1, "CoreGuiType"),
    }
}

/// Adds the methods of GUI objects to the method table the glue wraps.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;
    let method = |name: &'static str, f: fn(&Lua, &Rc<Shared>, &Args) -> mlua::Result<LuaValue>| {
        let s = shared.clone();
        let function = crate::runtime::call::guard(lua, name, move |lua, args| {
            let its = METHODS.iter().filter(|(method, _)| *method == name);
            let classes: Vec<&str> = its.map(|(_, class)| *class).collect();
            args.this_of_any(&s, &classes)?;
            f(lua, &s, &args)
        })?;
        methods.raw_set(name, function)
    };

    method("CaptureFocus", |_, s, args| {
        let id = args.this()?;
        refresh(s);
        let fires = {
            let mut gui = s.gui.gui.borrow_mut();
            gui.capture(&mut s.model.borrow_mut(), id)
        };
        fire_all(s, fires, None);
        Ok(LuaValue::Nil)
    })?;
    method("ReleaseFocus", |_, s, args| {
        let id = args.this()?;
        let entered = matches!(args.get(1), LuaValue::Boolean(true));
        let fires = {
            let mut gui = s.gui.gui.borrow_mut();
            if gui.focused() == Some(id) {
                gui.release(entered)
            } else {
                Vec::new()
            }
        };
        fire_all(s, fires, None);
        Ok(LuaValue::Nil)
    })?;
    method("IsFocused", |_, s, args| {
        let focused = s.gui.gui.borrow().focused();
        Ok(LuaValue::Boolean(focused == Some(args.this()?)))
    })?;
    method("Next", |_, s, args| turn(s, args, Turn::Next))?;
    method("Previous", |_, s, args| turn(s, args, Turn::Previous))?;
    method("JumpTo", |_, s, args| match args.optional_instance(1)? {
        Some(page) => turn(s, args, Turn::To(page)),
        None => args.bad(1, "Instance"),
    })?;
    method("JumpToIndex", |_, s, args| {
        turn(s, args, Turn::Index(args.number(1)? as i64))
    })?;
    method("GetGuiObjectsAtPosition", |lua, s, args| {
        let point = [args.number(1)? as f32, args.number(2)? as f32];
        refresh(s);
        let found = s.gui.gui.borrow_mut().at(point);
        let table = lua.create_table()?;
        for id in found {
            table.raw_push(s.instance(lua, id)?)?;
        }
        Ok(LuaValue::Table(table))
    })?;
    // There is no core interface to turn off. What was asked is kept, for a script that
    // asks back.
    method("SetCoreGuiEnabled", |_, s, args| {
        let bits = core_bits(args)?;
        let off = s.gui.core_off.get();
        let on = matches!(args.get(2), LuaValue::Boolean(true));
        s.gui
            .core_off
            .set(if on { off & !bits } else { off | bits });
        Ok(LuaValue::Nil)
    })?;
    method("GetCoreGuiEnabled", |_, s, args| {
        let bits = core_bits(args)?;
        Ok(LuaValue::Boolean(s.gui.core_off.get() & bits == 0))
    })?;
    method("SetCore", |_, _, args| {
        args.string(1)?;
        Ok(LuaValue::Nil)
    })?;
    method("GetFocusedTextBox", |lua, s, _| {
        let focused = s.gui.gui.borrow().focused();
        match focused {
            Some(id) => s.instance(lua, id),
            None => Ok(LuaValue::Nil),
        }
    })?;
    method("ApplyLayout", |_, s, _| {
        refresh(s);
        Ok(LuaValue::Nil)
    })?;
    method("GetTextSize", |lua, s, args| {
        let text = args.string(1)?;
        let size = args.number(2)? as f32;
        let face = match from_lua(args.get(3)) {
            Ok(Value::Enum(item)) if &*item.enum_name == "Font" => {
                let model = s.model.borrow();
                model
                    .class_db()
                    .enum_item("Font", item.value)
                    .and_then(|item| Face::from_legacy(&item.name))
            }
            _ => return args.bad(3, "Font"),
        };
        let bounds = match from_lua(args.get(4)) {
            Ok(Value::Vector2(bounds)) => bounds,
            _ => return args.bad(4, "Vector2"),
        };
        let face = face.unwrap_or_else(|| Face::from_name("LegacyArial"));
        let layout = s.gui.gui.borrow_mut().fonts.layout(&Request {
            wrapped: true,
            bounds: Some(bounds),
            ..Request::new(&text, &face, size.clamp(1.0, 100.0))
        });
        let size = layout.size.map(f32::ceil);
        s.to_lua(lua, &Value::Vector2(size))
    })?;

    let s = shared.clone();
    let inset = crate::runtime::call::guard(lua, "GetGuiInset", move |lua, args| {
        args.this()?;
        let from = s.to_lua(lua, &Value::Vector2([0.0, INSET]))?;
        let to = s.to_lua(lua, &Value::Vector2([0.0; 2]))?;
        Ok((from, to))
    })?;
    methods.raw_set("GetGuiInset", inset)
}
