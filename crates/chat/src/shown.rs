//! `TextChatMessage` instances: making them, and what a place's functions change of them.

use placewright_classdata::Record;
use placewright_core::{DataModel, InstanceId, Value};

use crate::tree::{
    config, is, name_color, plain, player_with, shown_name, text, tinted, user_of, SYSTEM, WHISPER,
};
use crate::{server::is_of_team, Hooks, Model};

/// What a message is made with.
pub struct Parts {
    pub id: String,
    pub channel: InstanceId,
    pub source: Option<InstanceId>,
    pub text: String,
    pub metadata: String,
    pub status: u32,
    pub stamp: i64,
}

pub fn set_status(model: &mut DataModel, message: InstanceId, status: u32) {
    let value = Value::enum_item("TextChatMessageStatus", status);
    let _ = model.set_unchecked(message, "Status", value);
}

/// What a message says before any of the place's functions changes it: who said it, and
/// its text, which shows letter for letter if a player wrote it.
pub fn write(model: &mut DataModel, message: InstanceId, said: &str, source: Option<InstanceId>) {
    let prefix = source.map_or(String::new(), |source| {
        let player = player_with(model, user_of(model, source));
        let name = player.map(|player| shown_name(model, player));
        let name = name.unwrap_or_else(|| model.name(source).unwrap_or_default().to_string());
        format!("{}:", plain(&name))
    });
    let shown = if source.is_some() {
        plain(said)
    } else {
        said.to_owned()
    };
    for (name, value) in [
        ("Text", shown),
        ("PrefixText", prefix),
        ("Translation", String::new()),
    ] {
        let _ = model.set_unchecked(message, name, Value::string(value));
    }
}

/// Makes a message, in no parent.
pub fn make(model: &mut DataModel, parts: &Parts) -> Option<InstanceId> {
    let message = model.create_unchecked("TextChatMessage").ok()?;
    let stamp: Value = Record::DateTime(parts.stamp).into();
    for (name, value) in [
        ("MessageId", Value::string(&*parts.id)),
        ("Metadata", Value::string(&*parts.metadata)),
        ("TextChannel", Value::Instance(Some(parts.channel))),
        ("TextSource", Value::Instance(parts.source)),
        ("Timestamp", stamp),
    ] {
        let _ = model.set_unchecked(message, name, value);
    }
    set_status(model, message, parts.status);
    write(model, message, &parts.text, parts.source);
    Some(message)
}

/// The text a script set in the properties it gave back.
pub fn own_text(model: &DataModel, given: InstanceId, name: &str) -> Option<String> {
    let set = model.is_modified(given, name) == Ok(true);
    set.then(|| text(model, given, name))
}

/// Has a message say what a `TextChatMessageProperties` does.
fn merge(model: &mut DataModel, message: InstanceId, given: InstanceId) {
    if !is(model, given, "TextChatMessageProperties") {
        return;
    }
    for name in ["Text", "PrefixText", "Translation"] {
        if let Some(text) = own_text(model, given, name) {
            let _ = model.set_unchecked(message, name, Value::string(text));
        }
    }
}

/// What the default channels do to their messages.
fn decorate(model: &mut DataModel, message: InstanceId, channel: InstanceId) {
    if !model.read(channel).flag("IsDefaultTextChannel", false) {
        return;
    }
    let name = model.name(channel).unwrap_or_default();
    let source = model.read(message).instance("TextSource");
    if &*name == SYSTEM {
        let error = text(model, message, "Metadata").contains("Error");
        let color = if error {
            [255, 90, 90]
        } else {
            [205, 208, 214]
        };
        let tinted = tinted(&text(model, message, "Text"), color);
        let _ = model.set_unchecked(message, "Text", Value::string(tinted));
    }
    let Some(source) = source else {
        return;
    };
    let user = user_of(model, source);
    let player = player_with(model, user);
    let color = name_color(model, player, user);
    let mut prefix = tinted(&text(model, message, "PrefixText"), color);
    if is_of_team(&name) {
        prefix = format!("{} {prefix}", tinted("[Team]", color));
    } else if name.starts_with(WHISPER) {
        let own = placewright_core::players::local_player(model);
        let way = if player.is_some() && player == own {
            "To"
        } else {
            "From"
        };
        let other = crate::client::whispers_to(model, channel);
        let whom = other.map_or(String::new(), |other| plain(&shown_name(model, other)));
        prefix = match way {
            "To" => format!("[To {whom}] {prefix}"),
            _ => format!("[From {whom}] {prefix}"),
        };
    }
    let _ = model.set_unchecked(message, "PrefixText", Value::string(prefix));
}

/// Runs what the place and the channel do to a message that comes in: the service's
/// function first, and then the channel's, or else what a default channel does.
pub fn incoming(model: &Model, message: InstanceId, channel: InstanceId) {
    let (first, then) = {
        let model = model.borrow();
        let of = |id| Hooks::of(&model, id).incoming.borrow().clone();
        (crate::tree::service(&model).and_then(of), of(channel))
    };
    if let Some(given) = first.and_then(|call| call(message)) {
        merge(&mut model.borrow_mut(), message, given);
    }
    match then {
        Some(call) => {
            if let Some(given) = call(message) {
                merge(&mut model.borrow_mut(), message, given);
            }
        }
        None => decorate(&mut model.borrow_mut(), message, channel),
    }
}

/// Runs `OnChatWindowAdded` for a message, and keeps what it gives with the message.
pub fn window_added(model: &Model, message: InstanceId) {
    let call = {
        let model = model.borrow();
        let service = crate::tree::service(&model);
        service.and_then(|service| Hooks::of(&model, service).window.borrow().clone())
    };
    let given = call.and_then(|call| call(message));
    keep(model, message, given, "ChatWindowMessageProperties");
}

/// The same of `OnBubbleAdded`.
pub fn bubble_added(model: &Model, message: InstanceId, over: Option<InstanceId>) {
    let call = {
        let model = model.borrow();
        let service = crate::tree::service(&model);
        service.and_then(|service| Hooks::of(&model, service).bubble.borrow().clone())
    };
    let given = call.and_then(|call| call(message, over));
    keep(model, message, given, "BubbleChatMessageProperties");
}

fn keep(model: &Model, message: InstanceId, given: Option<InstanceId>, class: &str) {
    let mut model = model.borrow_mut();
    let given = given.filter(|given| is(&model, *given, class));
    let _ = model.set_unchecked(message, class, Value::Instance(given));
}

/// `ChatWindowConfiguration:DeriveNewMessageProperties`: new properties that say what the
/// window's own do.
pub fn derive_message_properties(model: &mut DataModel) -> Option<InstanceId> {
    let made = model.create_unchecked("ChatWindowMessageProperties").ok()?;
    let config = config(model, "ChatWindowConfiguration");
    for name in [
        "FontFace",
        "TextColor3",
        "TextSize",
        "TextStrokeColor3",
        "TextStrokeTransparency",
    ] {
        let value = config.and_then(|config| model.get(config, name).ok());
        if let Some(value) = value {
            let _ = model.set_unchecked(made, name, value);
        }
    }
    Some(made)
}
