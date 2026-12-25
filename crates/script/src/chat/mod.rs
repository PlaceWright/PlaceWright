//! The chat as scripts see it: `TextChatService`, its channels and commands, and `Chat`.
//! What it does is in `placewright-chat`, which fires the signals here itself.

mod legacy;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mlua::{Function, Lua, MultiValue, ObjectLike, Thread, Value as LuaValue};
use placewright_chat::{self as chat, status, Hooks, Switches};
use placewright_core::humanoid::CLASS as HUMANOID;
use placewright_core::players::local_player;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_roles::{FilterRequest, TextContext, UserId};

use crate::characters::players::with_id;
use crate::remote::{decides, has_a_player, needs};
use crate::runtime::call::{cannot_cast, fail, instance_of, missing, Args};
use crate::runtime::given::Given;
use crate::runtime::services::{nothing, one, settle, Does, ServiceMethod};
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::Shared;
use crate::values::from_lua;

pub(crate) use legacy::METHODS as OLDER_METHODS;

const SERVICE: &str = "TextChatService";
const CHANNEL: &str = "TextChannel";
const MESSAGE: &str = "TextChatMessage";

pub(crate) const SIGNALS: &[(&str, &[&str])] = &[
    (
        SERVICE,
        &["SendingMessage", "MessageReceived", "BubbleDisplayed"],
    ),
    (CHANNEL, &["MessageReceived"]),
    ("TextChatCommand", &["Triggered"]),
    ("Chat", &["Chatted"]),
];

/// The functions a script may set, by class.
pub(crate) const CALLBACKS: [(&str, &str); 5] = [
    (SERVICE, INCOMING),
    (SERVICE, "OnChatWindowAdded"),
    (SERVICE, "OnBubbleAdded"),
    (CHANNEL, INCOMING),
    (CHANNEL, "ShouldDeliverCallback"),
];

const INCOMING: &str = "OnIncomingMessage";

pub(crate) const METHODS: &[ServiceMethod] = &[
    (CHANNEL, "SendAsync", Does::Waits(send)),
    (
        CHANNEL,
        "DisplaySystemMessage",
        Does::Answers(say_of_system),
    ),
    (CHANNEL, "AddUserAsync", Does::Waits(add_user)),
    (
        CHANNEL,
        "SetDirectChatRequester",
        Does::Answers(set_requester),
    ),
    (SERVICE, "DisplayBubble", Does::Answers(bubble)),
    (SERVICE, "CanUserChatAsync", Does::Waits(can_chat)),
    (SERVICE, "CanUsersChatAsync", Does::Waits(can_both_chat)),
    (SERVICE, "CanUsersDirectChatAsync", Does::Waits(can_direct)),
    (SERVICE, "GetChatGroupsAsync", Does::Waits(groups)),
    (
        "ChatWindowConfiguration",
        "DeriveNewMessageProperties",
        Does::Answers(derive),
    ),
];

type Answer = mlua::Result<MultiValue>;

/// A script that waits for the server to answer what it sent.
struct Sent {
    thread: Thread,
    message: InstanceId,
    /// Keeps the message for as long as it waits.
    held: LuaValue,
}

#[derive(Default)]
pub(crate) struct ChatState {
    /// The service that was given what the chat asks this side for.
    supplied: Cell<Option<InstanceId>>,
    sent: RefCell<Vec<Sent>>,
    older: legacy::Callbacks,
}

/// Whether the instance is a message of the chat's, which no script may write to.
pub(crate) fn is_message(model: &DataModel, id: InstanceId) -> bool {
    model.is_a(id, MESSAGE) == Ok(true)
}

/// A script set one of [`CALLBACKS`], or took it away.
pub(crate) fn set_callback(s: &Rc<Shared>, id: InstanceId, name: &str, function: Option<Function>) {
    let hooks = Hooks::of(&s.model.borrow(), id);
    let given = function.map(|function| Given::new(s, function));
    let message = |id| Value::Instance(Some(id));
    match name {
        "ShouldDeliverCallback" => hooks.set_should_deliver(given.map(|given| {
            Rc::new(move |said, to| {
                given.is_over() || given.ask_whether(&[message(said), message(to)])
            }) as _
        })),
        "OnBubbleAdded" => hooks.set_bubble_added(given.map(|given| {
            Rc::new(move |said, over| given.ask_instance(&[message(said), Value::Instance(over)]))
                as _
        })),
        _ => {
            let call = given.map(|given| {
                Rc::new(move |said| given.ask_instance(&[message(said)])) as chat::Decorate
            });
            if name == INCOMING {
                hooks.set_incoming(call);
            } else {
                hooks.set_window_added(call);
            }
        }
    }
}

/// Gives the chat what it asks this side for, once there is one; resumes the scripts whose
/// messages were answered; and lets go of the messages the chat is done with. The runtime
/// calls it at the start of each step.
pub(crate) fn step(s: &Rc<Shared>, lua: &Lua) {
    let service = s.model.borrow().service(SERVICE);
    if service.is_none() {
        return;
    }
    if s.chat.supplied.replace(service) != service {
        supply(s);
    }
    let sent = s.chat.sent.take();
    let (still, answered): (Vec<Sent>, Vec<Sent>) =
        sent.into_iter().partition(|sent| waits(s, sent.message));
    s.chat.sent.borrow_mut().extend(still);
    for sent in answered {
        settle(s, lua, sent.thread, Ok(vec![sent.held]));
    }
    let done = chat::take_done(&s.model.borrow());
    crate::runtime::services::loosen(s, done);
}

fn waits(s: &Shared, message: InstanceId) -> bool {
    s.model.borrow().read(message).item("Status", 0) == status::SENDING
}

fn supply(s: &Rc<Shared>) {
    let model = s.model.borrow();
    let weak = Rc::downgrade(s);
    chat::set_clock(
        &model,
        Rc::new(move || weak.upgrade().map_or(0.0, |s| s.unix_time())),
    );
    let weak = Rc::downgrade(s);
    chat::set_filter(
        &model,
        Rc::new(move |asked, answer| {
            let there = weak.upgrade().and_then(|s| Some((s.lua.try_upgrade()?, s)));
            let Some((lua, s)) = there else {
                return answer(Err("the runtime has stopped".to_owned()));
            };
            let request = FilterRequest {
                text: asked.text.to_owned(),
                from: UserId(asked.from),
                to: asked.to.map(UserId),
                context: match asked.to {
                    Some(_) => TextContext::Private,
                    None => TextContext::Public,
                },
            };
            let then = Box::new(move |_: &Rc<Shared>, _: &Lua, shown| answer(shown));
            crate::services::ask_filter((&s, &lua), request, then);
        }),
    );
    let weak = Rc::downgrade(s);
    chat::set_emote(
        &model,
        Rc::new(move |name| weak.upgrade().is_some_and(|s| plays_emote(&s, name))),
    );
}

/// Has the player's own character play an emote, if it has one of that name.
fn plays_emote(s: &Shared, name: &str) -> bool {
    let humanoid = {
        let model = s.model.borrow();
        let character = crate::interface::devices::local_character(&model);
        character.and_then(|character| model.find_first_child_of_class(character, HUMANOID).ok()?)
    };
    let (Some(humanoid), Some(lua)) = (humanoid, s.lua.try_upgrade()) else {
        return false;
    };
    let Ok(LuaValue::UserData(humanoid)) = s.instance(&lua, humanoid) else {
        return false;
    };
    // It fails if there is none of the name.
    let played = humanoid.call_method::<LuaValue>("PlayEmoteAsync", name);
    played.is_ok()
}

// ----- Channels -----

/// The metadata that may follow what is said.
fn metadata(args: &Args) -> mlua::Result<String> {
    match args.get(2) {
        LuaValue::Nil => Ok(String::new()),
        _ => args.cast_string(2),
    }
}

fn send(
    lua: &Lua,
    s: &Rc<Shared>,
    channel: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    needs(has_a_player(s), "SendAsync", "client")?;
    let (said, metadata) = (args.cast_string(1)?, metadata(args)?);
    let Some(message) = chat::send(&s.model, channel, &said, &metadata) else {
        return fail("The message could not be sent");
    };
    flush_if_immediate(s);
    let held = s.instance(lua, message)?;
    if waits(s, message) {
        s.chat.sent.borrow_mut().push(Sent {
            thread,
            message,
            held,
        });
    } else {
        settle(s, lua, thread, Ok(vec![held]));
    }
    Ok(())
}

fn say_of_system(lua: &Lua, s: &Rc<Shared>, channel: InstanceId, args: &Args) -> Answer {
    needs(has_a_player(s), "DisplaySystemMessage", "client")?;
    let (says, metadata) = (args.cast_string(1)?, metadata(args)?);
    let made = chat::display_system_message(&s.model, channel, &says, &metadata);
    flush_if_immediate(s);
    match made {
        Some(message) => one(lua, s.instance(lua, message)?),
        None => one(lua, LuaValue::Nil),
    }
}

fn add_user(
    lua: &Lua,
    s: &Rc<Shared>,
    channel: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    needs(decides(s), "AddUserAsync", "server")?;
    let user = args.cast_number(1)? as i64;
    let added = chat::add_user(&mut s.model.borrow_mut(), channel, user);
    flush_if_immediate(s);
    let (source, is_new) = match added {
        Some((source, is_new)) => (s.instance(lua, source)?, is_new),
        None => (LuaValue::Nil, false),
    };
    settle(s, lua, thread, Ok(vec![source, LuaValue::Boolean(is_new)]));
    Ok(())
}

fn set_requester(_: &Lua, s: &Rc<Shared>, channel: InstanceId, args: &Args) -> Answer {
    needs(decides(s), "SetDirectChatRequester", "server")?;
    let player = instance_arg(s, args, 1, "Player")?;
    chat::set_direct_requester(&mut s.model.borrow_mut(), channel, player);
    flush_if_immediate(s);
    nothing()
}

/// The argument at `index`, which must be an instance of `class`.
fn instance_arg(s: &Shared, args: &Args, index: usize, class: &str) -> mlua::Result<InstanceId> {
    let given = args.get(index);
    match instance_of(given) {
        Some(id) if s.model.borrow().is_a(id, class) == Ok(true) => Ok(id),
        _ if given.is_nil() => missing(index),
        _ => cannot_cast(given, class),
    }
}

// ----- The service -----

fn bubble(_: &Lua, s: &Rc<Shared>, _: InstanceId, args: &Args) -> Answer {
    needs(has_a_player(s), "DisplayBubble", "client")?;
    let over = part_or_character(s, args)?;
    let says = args.cast_string(2)?;
    chat::display_bubble(&s.model, over, &says);
    flush_if_immediate(s);
    nothing()
}

/// What is to speak: the first argument.
fn part_or_character(s: &Shared, args: &Args) -> mlua::Result<InstanceId> {
    let over = instance_arg(s, args, 1, "Instance")?;
    let model = s.model.borrow();
    if ["BasePart", "Model"]
        .iter()
        .any(|class| model.is_a(over, class) == Ok(true))
    {
        return Ok(over);
    }
    fail("The part or character must be a BasePart or a Model")
}

fn here(s: &Shared, args: &Args, index: usize) -> mlua::Result<i64> {
    let user = args.cast_number(index)? as i64;
    match with_id(&s.model.borrow(), user) {
        Some(_) => Ok(user),
        None => fail(format!("The user {user} is not in this server")),
    }
}

/// Everyone who is here may chat. A client may ask that of its own player alone.
fn can_chat(
    lua: &Lua,
    s: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let user = here(s, args, 1)?;
    if !decides(s) {
        let model = s.model.borrow();
        let own = local_player(&model);
        if own.map(|own| model.read(own).whole("UserId", 0)) != Some(user) {
            return fail("CanUserChatAsync can only be called for the local player on the client");
        }
    }
    settle(s, lua, thread, Ok(vec![LuaValue::Boolean(true)]));
    Ok(())
}

fn can_both_chat(
    lua: &Lua,
    s: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    needs(decides(s), "CanUsersChatAsync", "server")?;
    here(s, args, 1)?;
    here(s, args, 2)?;
    settle(s, lua, thread, Ok(vec![LuaValue::Boolean(true)]));
    Ok(())
}

/// The list that is the argument at `index`.
fn listed(args: &Args, index: usize) -> mlua::Result<Vec<LuaValue>> {
    match args.get(index) {
        LuaValue::Table(list) => list.sequence_values().collect(),
        LuaValue::Nil => missing(index),
        given => cannot_cast(given, "Array"),
    }
}

fn can_direct(
    lua: &Lua,
    s: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    needs(decides(s), "CanUsersDirectChatAsync", "server")?;
    here(s, args, 1)?;
    let list = lua.create_table()?;
    for user in listed(args, 2)? {
        let is_here = match from_lua(&user) {
            Ok(Value::Number(id)) => with_id(&s.model.borrow(), id as i64).is_some(),
            _ => return cannot_cast(&user, "int64"),
        };
        if is_here {
            list.raw_push(user)?;
        }
    }
    settle(s, lua, thread, Ok(vec![LuaValue::Table(list)]));
    Ok(())
}

/// The one group everyone is in: nobody here is kept from anybody.
const GROUP: &str = "1";

fn groups(
    lua: &Lua,
    s: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    needs(decides(s), "GetChatGroupsAsync", "server")?;
    let all = lua.create_table()?;
    for player in listed(args, 1)? {
        let is_player = instance_of(&player)
            .is_some_and(|player| s.model.borrow().is_a(player, "Player") == Ok(true));
        if !is_player {
            return cannot_cast(&player, "Player");
        }
        all.raw_push(lua.create_sequence_from([GROUP])?)?;
    }
    settle(s, lua, thread, Ok(vec![LuaValue::Table(all)]));
    Ok(())
}

fn derive(lua: &Lua, s: &Rc<Shared>, _: InstanceId, _: &Args) -> Answer {
    let made = chat::derive_message_properties(&mut s.model.borrow_mut());
    match made {
        Some(made) => one(lua, s.instance(lua, made)?),
        None => one(lua, LuaValue::Nil),
    }
}

// ----- What `StarterGui` switches -----

/// `SetCoreGuiEnabled` with `Chat` or `All`.
pub(crate) fn turn(s: &Shared, on: bool) {
    Switches::of(&s.model.borrow()).off.set(!on);
}

/// The game's developer left the chat out.
pub(crate) fn leave_out(s: &Shared) {
    Switches::of(&s.model.borrow()).left_out.set(true);
}

/// `SetCore("ChatActive")`.
pub(crate) fn open(s: &Shared, open: bool) {
    Switches::of(&s.model.borrow()).active.set(Some(open));
}

/// `GetCore("ChatActive")`: whether the window is open.
pub(crate) fn is_open(s: &Shared) -> bool {
    let model = s.model.borrow();
    let is_touch = s.devices.preferred() == 2;
    let switches = Switches::of(&model);
    if switches.left_out.get() {
        return false;
    }
    let set = switches.active.get();
    set.unwrap_or_else(|| chat::starts_open(is_touch, crate::interface::navigation::screen(&model)))
}

/// `SetCore("ChatMakeSystemMessage")`: a line in the system's channel that looks as the
/// table says.
pub(crate) fn make_system_message(s: &Shared, about: &mlua::Table) -> mlua::Result<()> {
    let says = match about.get::<LuaValue>("Text")? {
        LuaValue::String(text) => text.to_string_lossy(),
        LuaValue::Integer(n) => n.to_string(),
        LuaValue::Number(n) => n.to_string(),
        _ => return Ok(()),
    };
    let mut tag = String::new();
    if let Ok(Value::Color3(color)) = from_lua(&about.get("Color")?) {
        let [r, g, b] = color.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        tag += &format!(" color=\"rgb({r},{g},{b})\"");
    }
    if let Ok(Value::Enum(font)) = from_lua(&about.get("Font")?) {
        let model = s.model.borrow();
        let number = placewright_core::EnumKey::Number(font.value);
        if let Some(item) = model.class_db().enum_item("Font", number) {
            tag += &format!(" face=\"{}\"", item.name);
        }
    }
    if let Ok(Value::Number(size)) = from_lua(&about.get("TextSize")?) {
        tag += &format!(" size=\"{}\"", size.round());
    }
    let says = chat::plain(&says);
    let line = if tag.is_empty() {
        says
    } else {
        format!("<font{tag}>{says}</font>")
    };
    chat::system(&s.model, &line, "");
    flush_if_immediate(s);
    Ok(())
}
