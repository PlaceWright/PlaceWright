//! `TextService`: how large a text is, what a font family has, and how a text a player
//! wrote may be shown to others.

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{Lua, MultiValue, Thread, Value as LuaValue};
use placewright_core::value::Font;
use placewright_core::{InstanceId, Value};
use placewright_roles::{FilterRequest, TextContext, UserId};
use placewright_text::{Face, FamilyInfo, Request};

use crate::runtime::call::{cannot_cast, fail, instance_of, missing, or_fail, Args};
use crate::runtime::services::{make_loose, one, settle, Does, ServiceMethod};
use crate::runtime::Shared;
use crate::values::value_types::enum_arg;

const SERVICE: &str = "TextService";
const PARAMS: &str = "GetTextBoundsParams";
const RESULT: &str = "TextFilterResult";

/// `Enum.TextFilterContext`.
const PUBLIC_CHAT: u32 = 1;
const PRIVATE_CHAT: u32 = 2;

/// How long a script waits for a font, in seconds. After that it is given the size by
/// estimate.
const LONGEST: f64 = 30.0;
/// How long a script waits where nothing has ever loaded a font, as on a server.
const UNFED: f64 = 0.1;

pub(super) const METHODS: &[ServiceMethod] = &[
    (SERVICE, "GetTextSize", Does::Answers(text_size)),
    (SERVICE, "GetTextBoundsAsync", Does::Waits(text_bounds)),
    (SERVICE, "GetTextSizeOffsetAsync", Does::Waits(size_offset)),
    (SERVICE, "GetFamilyInfoAsync", Does::Waits(family_info)),
    (SERVICE, "FilterStringAsync", Does::Waits(filter)),
    (
        SERVICE,
        "FilterAndTranslateStringAsync",
        Does::Waits(filter_and_translate),
    ),
    (
        RESULT,
        "GetNonChatStringForBroadcastAsync",
        Does::Waits(for_everyone),
    ),
    (
        RESULT,
        "GetNonChatStringForUserAsync",
        Does::Waits(for_user),
    ),
    (RESULT, "GetChatForUserAsync", Does::Waits(for_user)),
];

/// What a thread waits for a font to tell it.
enum Asked {
    Bounds(Measured),
    Family(Rc<str>),
}

/// A text to be measured, as a `GetTextBoundsParams` had it when it was given.
struct Measured {
    text: Rc<str>,
    face: Face,
    size: f32,
    width: f32,
    rich: bool,
}

struct Waiting {
    asked: Asked,
    since: f64,
    thread: Thread,
}

#[derive(Default)]
pub(crate) struct TextState {
    waiting: RefCell<Vec<Waiting>>,
}

/// What a `TextFilterResult` was made of.
struct Filtered {
    text: String,
    from: UserId,
    context: TextContext,
    /// As everyone may read it.
    shown: String,
}

/// Where a `TextFilterResult` keeps it, until which it says it has none.
type Kept = RefCell<Option<Filtered>>;

// ----- Sizes -----

/// A side of the box a text is for: one of no size does not bound it.
fn side(size: f32) -> f32 {
    if size > 0.0 {
        size
    } else {
        f32::INFINITY
    }
}

fn text_size(lua: &Lua, s: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    for index in 1..=4 {
        if args.get(index).is_nil() {
            return missing(index);
        }
    }
    let text = args.cast_string(1)?;
    let size = args.cast_number(2)? as f32;
    let font = enum_arg(s, args, 3, "Font", 0)?;
    let Ok(Value::Vector2(frame)) = crate::values::from_lua(args.get(4)) else {
        return cannot_cast(args.get(4), "Vector2");
    };
    let face = {
        let model = s.model.borrow();
        let item = model.class_db().enum_item("Font", font);
        item.and_then(|item| Face::from_legacy(&item.name))
    };
    let face = face.unwrap_or_else(|| Face::from_name("LegacyArial"));
    let layout = s.gui.gui.borrow_mut().fonts.layout(&Request {
        wrapped: true,
        bounds: Some(frame.map(side)),
        ..Request::new(&text, &face, size.max(1.0))
    });
    let size = Value::Vector2(layout.size.map(f32::ceil));
    one(lua, s.to_lua(lua, &size)?)
}

fn text_bounds(
    lua: &Lua,
    s: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    if args.get(1).is_nil() {
        return missing(1);
    }
    let asked = {
        let model = s.model.borrow();
        let params = instance_of(args.get(1)).filter(|id| model.is_a(*id, PARAMS) == Ok(true));
        let Some(params) = params else {
            return cannot_cast(args.get(1), PARAMS);
        };
        let read = model.read(params);
        let face = match model.get(params, "Font") {
            Ok(Value::Font(font)) => face_of(&font),
            _ => Face::from_name("SourceSansPro"),
        };
        Measured {
            text: read.text("Text").unwrap_or_default(),
            face,
            size: read.number("Size", 20.0),
            width: read.number("Width", 0.0),
            rich: read.flag("RichText", false),
        }
    };
    begin(s, lua, Asked::Bounds(asked), thread);
    Ok(())
}

fn face_of(font: &Font) -> Face {
    let italic = font.style == placewright_core::value::FontStyle::Italic;
    Face::new(&font.family, font.weight, italic)
}

/// There is no setting for larger text here: the offset is that of the usual size.
fn size_offset(
    lua: &Lua,
    s: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    args.cast_number(1)?;
    settle(s, lua, thread, Ok(vec![LuaValue::Integer(0)]));
    Ok(())
}

fn family_info(
    lua: &Lua,
    s: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    if args.get(1).is_nil() {
        return missing(1);
    }
    let family: Rc<str> = args.cast_string(1)?.into();
    begin(s, lua, Asked::Family(family), thread);
    Ok(())
}

fn begin(shared: &Rc<Shared>, lua: &Lua, asked: Asked, thread: Thread) {
    let waiting = Waiting {
        asked,
        since: shared.scheduler.borrow().time(),
        thread,
    };
    if let Some(waiting) = look(shared, lua, waiting) {
        shared.services.text.waiting.borrow_mut().push(waiting);
    }
}

/// Looks again for what threads wait for. Called at the start of each step.
pub(super) fn step(shared: &Rc<Shared>, lua: &Lua) {
    let waiting = std::mem::take(&mut *shared.services.text.waiting.borrow_mut());
    let still: Vec<_> = waiting
        .into_iter()
        .filter_map(|waiting| look(shared, lua, waiting))
        .collect();
    shared.services.text.waiting.borrow_mut().extend(still);
}

/// Answers a thread if it can be, and gives it back if it must wait on.
fn look(shared: &Rc<Shared>, lua: &Lua, waiting: Waiting) -> Option<Waiting> {
    let now = shared.scheduler.borrow().time();
    let mut gui = shared.gui.gui.borrow_mut();
    let longest = if gui.fonts.is_fed() { LONGEST } else { UNFED };
    let is_late = now - waiting.since >= longest;
    let outcome = match &waiting.asked {
        Asked::Bounds(asked) => {
            let layout = gui.fonts.layout(&Request {
                rich: asked.rich,
                wrapped: true,
                bounds: Some([side(asked.width), f32::INFINITY]),
                ..Request::new(&asked.text, &asked.face, asked.size.max(1.0))
            });
            if layout.pending && !is_late {
                return Some(waiting);
            }
            let size = Value::Vector2(layout.size.map(f32::ceil));
            shared.to_lua(lua, &size)
        }
        Asked::Family(family) => match gui.fonts.family_info(family) {
            FamilyInfo::Coming if !is_late => return Some(waiting),
            FamilyInfo::Known { name, faces } => family_table(shared, lua, &name, &faces),
            _ => fail("Temp read failed."),
        },
    };
    drop(gui);
    settle(
        shared,
        lua,
        waiting.thread,
        outcome.map(|value| vec![value]),
    );
    None
}

/// The names of the weights fonts have, by hundreds.
const WEIGHTS: [(u16, &str); 9] = [
    (100, "Thin"),
    (200, "Extra Light"),
    (300, "Light"),
    (400, "Regular"),
    (500, "Medium"),
    (600, "Semi Bold"),
    (700, "Bold"),
    (800, "Extra Bold"),
    (900, "Heavy"),
];

fn family_table(
    shared: &Shared,
    lua: &Lua,
    name: &str,
    faces: &[(u16, bool)],
) -> mlua::Result<LuaValue> {
    let list = lua.create_table()?;
    for &(weight, italic) in faces {
        let known = WEIGHTS.iter().min_by_key(|(of, _)| of.abs_diff(weight));
        let (weight, named) = *known.unwrap_or(&WEIGHTS[3]);
        let named = match (named, italic) {
            (named, false) => named.to_owned(),
            ("Regular", true) => "Italic".to_owned(),
            (named, true) => format!("{named} Italic"),
        };
        let face = lua.create_table()?;
        face.raw_set("Name", named)?;
        let weight = Value::enum_item("FontWeight", u32::from(weight));
        face.raw_set("Weight", shared.to_lua(lua, &weight)?)?;
        let style = Value::enum_item("FontStyle", u32::from(italic));
        face.raw_set("Style", shared.to_lua(lua, &style)?)?;
        list.raw_push(face)?;
    }
    let info = lua.create_table()?;
    info.raw_set("Name", name)?;
    info.raw_set("Faces", list)?;
    Ok(LuaValue::Table(info))
}

// ----- Filtering -----

/// Asks the game's filter, if it has one: without one a text is shown as it is.
pub(crate) fn ask(
    (shared, lua): (&Rc<Shared>, &Lua),
    request: FilterRequest,
    then: super::Then<Result<String, String>>,
) {
    let mut outside = shared.services.outside.borrow_mut();
    let Some(filter) = &mut outside.filter else {
        drop(outside);
        return then(shared, lua, Ok(request.text));
    };
    let id = filter.request(request);
    drop(outside);
    shared.services.filtering.borrow_mut().insert(id, then);
}

fn sender(shared: &Shared, args: &Args, index: usize) -> mlua::Result<UserId> {
    let user = args.cast_number(index)? as i64;
    match crate::characters::players::with_id(&shared.model.borrow(), user) {
        Some(_) => Ok(UserId(user)),
        None => fail("The sender must be connected to the current server"),
    }
}

fn filter(
    lua: &Lua,
    s: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    if s.players.borrow().follows() {
        return fail("Must only be called from server scripts");
    }
    for index in 1..=2 {
        if args.get(index).is_nil() {
            return missing(index);
        }
    }
    let text = args.cast_string(1)?;
    let context = match enum_arg(s, args, 3, "TextFilterContext", PRIVATE_CHAT)? {
        PUBLIC_CHAT => TextContext::Public,
        _ => TextContext::Private,
    };
    let from = sender(s, args, 2)?;
    // What everyone may read is the strictest, so it is asked for whatever the text is
    // for; what one player may is asked for when a script wants it.
    let request = FilterRequest {
        text: text.clone(),
        from,
        to: None,
        context: TextContext::Public,
    };
    let then = move |shared: &Rc<Shared>, lua: &Lua, answer: Result<String, String>| {
        let made = answer.map_err(|why| failed(&why)).and_then(|shown| {
            let id = make_loose(shared, RESULT, [])?;
            let model = shared.model.borrow();
            let kept = or_fail(model.attached::<Kept>(id))?;
            kept.replace(Some(Filtered {
                text,
                from,
                context,
                shown,
            }));
            drop(model);
            shared.instance(lua, id)
        });
        settle(shared, lua, thread, made.map(|made| vec![made]));
    };
    ask((s, lua), request, Box::new(then));
    Ok(())
}

/// The game's own filter said why, which is for the developer's log and not for a text
/// shown to players: the script hears that it failed.
fn failed(why: &str) -> mlua::Error {
    mlua::Error::RuntimeError(format!("The text could not be filtered: {why}"))
}

fn filter_and_translate(
    _: &Lua,
    s: &Rc<Shared>,
    _: InstanceId,
    _: &Args,
    _: Thread,
) -> mlua::Result<()> {
    if s.players.borrow().follows() {
        return fail("Must only be called from server scripts");
    }
    fail("FilterAndTranslateStringAsync is no longer supported")
}

fn for_everyone(
    lua: &Lua,
    s: &Rc<Shared>,
    id: InstanceId,
    _: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let shown = {
        let model = s.model.borrow();
        let kept = or_fail(model.attached::<Kept>(id))?;
        let kept = kept.borrow();
        let shown = kept.as_ref().map_or("", |kept| kept.shown.as_str());
        lua.create_string(shown)?
    };
    settle(s, lua, thread, Ok(vec![LuaValue::String(shown)]));
    Ok(())
}

fn for_user(
    lua: &Lua,
    s: &Rc<Shared>,
    id: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    if args.get(1).is_nil() {
        return missing(1);
    }
    let to = UserId(args.cast_number(1)? as i64);
    let request = {
        let model = s.model.borrow();
        let kept = or_fail(model.attached::<Kept>(id))?;
        let kept = kept.borrow();
        let Some(kept) = kept.as_ref() else {
            return fail("This result holds no text");
        };
        FilterRequest {
            text: kept.text.clone(),
            from: kept.from,
            to: Some(to),
            context: kept.context,
        }
    };
    let then = move |shared: &Rc<Shared>, lua: &Lua, answer: Result<String, String>| {
        let shown = answer.map_err(|why| failed(&why));
        let shown = shown.and_then(|shown| Ok(LuaValue::String(lua.create_string(&shown)?)));
        settle(shared, lua, thread, shown.map(|shown| vec![shown]));
    };
    ask((s, lua), request, Box::new(then));
    Ok(())
}
