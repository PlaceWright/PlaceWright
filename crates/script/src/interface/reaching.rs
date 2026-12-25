//! `ClickDetector`, `ProximityPrompt` and `DragDetector` as scripts see them, over
//! `placewright-interact`, which does what they do and fires their signals.

use std::rc::Rc;

use mlua::{Lua, MultiValue, Value as LuaValue};
use placewright_core::{InstanceId, Value};
use placewright_interact::{self as interact, Functions};

use crate::runtime::call::{cannot_cast, missing, Args};
use crate::runtime::given::Given;
use crate::runtime::services::{nothing, one, Does, ServiceMethod};
use crate::runtime::signal::ConnectionRef;
use crate::runtime::Shared;
use crate::values::from_lua;

const DRAG: &str = "DragDetector";
const PROMPT: &str = "ProximityPrompt";

pub(crate) const SIGNALS: &[(&str, &[&str])] = &[
    (
        "ClickDetector",
        &[
            "MouseClick",
            "mouseClick",
            "RightMouseClick",
            "MouseHoverEnter",
            "MouseHoverLeave",
        ],
    ),
    (DRAG, &["DragStart", "DragContinue", "DragEnd"]),
    (
        PROMPT,
        &[
            "Triggered",
            "TriggerEnded",
            "PromptButtonHoldBegan",
            "PromptButtonHoldEnded",
            "PromptShown",
            "PromptHidden",
            "IndicatorShown",
            "IndicatorHidden",
        ],
    ),
    (
        "ProximityPromptService",
        &[
            "PromptTriggered",
            "PromptTriggerEnded",
            "PromptButtonHoldBegan",
            "PromptButtonHoldEnded",
            "PromptShown",
            "PromptHidden",
            "IndicatorShown",
            "IndicatorHidden",
        ],
    ),
];

pub(crate) const METHODS: &[ServiceMethod] = &[
    (PROMPT, "InputHoldBegin", Does::Answers(hold_begin)),
    (PROMPT, "InputHoldEnd", Does::Answers(hold_end)),
    (DRAG, "AddConstraintFunction", Does::Answers(add_constraint)),
    (DRAG, "SetDragStyleFunction", Does::Answers(set_style)),
    (
        DRAG,
        "SetPermissionPolicyFunction",
        Does::Answers(set_permit),
    ),
    (DRAG, "GetReferenceFrame", Does::Answers(reference_frame)),
    (DRAG, "RestartDrag", Does::Answers(restart)),
];

type Answer = mlua::Result<MultiValue>;

fn hold_begin(_: &Lua, s: &Rc<Shared>, id: InstanceId, _: &Args) -> Answer {
    interact::input_hold_begin(&s.model.borrow(), id);
    nothing()
}

fn hold_end(_: &Lua, s: &Rc<Shared>, id: InstanceId, _: &Args) -> Answer {
    interact::input_hold_end(&s.model.borrow(), id);
    nothing()
}

fn functions(s: &Shared, detector: InstanceId) -> Rc<Functions> {
    Functions::of(&s.model.borrow(), detector)
}

/// A function that gives no frame leaves the motion as it was.
fn add_constraint(lua: &Lua, s: &Rc<Shared>, id: InstanceId, args: &Args) -> Answer {
    let priority = args.cast_number(1)? as i64;
    let given = Given::from_args(s, args, 2)?;
    let constrain = move |frame| match given.ask(&[Value::CFrame(frame)]).map(|v| from_lua(&v)) {
        Some(Ok(Value::CFrame(to))) => to,
        _ => frame,
    };
    let number = functions(s, id).add_constraint(priority, Rc::new(constrain));
    one(
        lua,
        lua.create_userdata(ConnectionRef::Constraint(id, number))?,
    )
}

pub(crate) fn is_bound(s: &Shared, detector: InstanceId, number: u64) -> bool {
    s.model.borrow().is_destroyed(detector) == Ok(false)
        && functions(s, detector).has_constraint(number)
}

pub(crate) fn unbind(s: &Shared, detector: InstanceId, number: u64) {
    functions(s, detector).remove_constraint(number);
}

/// The function a method is given to put in place of the last, or none for nil.
fn replacing(s: &Rc<Shared>, args: &Args) -> mlua::Result<Option<Given>> {
    match args.get(1) {
        LuaValue::Nil if args.all().len() < 2 => missing(1),
        LuaValue::Nil => Ok(None),
        LuaValue::Function(function) => Ok(Some(Given::new(s, function.clone()))),
        given => cannot_cast(given, "Function"),
    }
}

fn set_style(_: &Lua, s: &Rc<Shared>, id: InstanceId, args: &Args) -> Answer {
    let style = replacing(s, args)?.map(|given| {
        let style = move |ray| match from_lua(&given.ask(&[interact::ray_value(ray)])?) {
            Ok(Value::CFrame(to)) => Some(to),
            _ => None,
        };
        Rc::new(style) as _
    });
    functions(s, id).set_style(style);
    nothing()
}

fn set_permit(_: &Lua, s: &Rc<Shared>, id: InstanceId, args: &Args) -> Answer {
    let permit = replacing(s, args)?.map(|given| {
        // The function of a script that was stopped forbids nothing, as none does.
        let permit = move |player, part| {
            given.is_over()
                || given.ask_whether(&[Value::Instance(player), Value::Instance(Some(part))])
        };
        Rc::new(permit) as _
    });
    functions(s, id).set_permit(permit);
    nothing()
}

fn reference_frame(lua: &Lua, s: &Rc<Shared>, id: InstanceId, _: &Args) -> Answer {
    let frame = interact::reference_frame(&s.model.borrow(), id);
    one(lua, s.to_lua(lua, &Value::CFrame(frame))?)
}

fn restart(_: &Lua, s: &Rc<Shared>, id: InstanceId, _: &Args) -> Answer {
    interact::restart(&s.model.borrow(), id);
    nothing()
}
