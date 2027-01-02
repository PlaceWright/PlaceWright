//! A client's side: saying things, and taking in what the server delivers.

use std::rc::Rc;

use placewright_core::players::{self, local_player};
use placewright_core::word::{say, take_heard, Details, Word};
use placewright_core::{DataModel, InstanceId, Value};

use crate::commands::{matching, DEFAULT};
use crate::shown::{self, Parts};
use crate::tree::{
    self, channel, is, player_with, shown_name, source, text, user_of, GENERAL, SYSTEM, WHISPER,
};
use crate::{status, words, Event, Model, NoEmote, Room, Switches, LONGEST};

/// The other player of a whisper's channel, for the local one.
pub fn whispers_to(model: &DataModel, channel: InstanceId) -> Option<InstanceId> {
    let name = model.name(channel).ok()?;
    let own = user_of(model, local_player(model)?);
    let (low, high) = name.strip_prefix(WHISPER)?.split_once('_')?;
    let users = [low, high].map(|user| user.parse::<i64>().ok());
    let other = users.into_iter().flatten().find(|user| *user != own)?;
    player_with(model, other)
}

fn fire(model: &Model, id: InstanceId, signal: &str, args: &[Value]) {
    model.borrow_mut().fire_named(id, signal, args);
}

/// Whether a message has a bubble: none, a new one, or the one it had.
#[derive(Clone, Copy, PartialEq)]
enum Over {
    None,
    New,
    Again,
}

/// Shows a message that came in, once the place's functions have seen it.
fn show(model: &Model, room: &Room, message: InstanceId, channel: InstanceId, over: Over) {
    shown::incoming(model, message, channel);
    if Switches::of(&model.borrow()).left_out.get() {
        return;
    }
    shown::window_added(model, message);
    if over != Over::None {
        shown::bubble_added(model, message, None);
        room.tell(Event::Bubble {
            message,
            over: None,
            again: over == Over::Again,
        });
    }
    room.tell(Event::Line(message));
}

fn received(model: &Model, message: InstanceId, channel: InstanceId) {
    let service = tree::service(&model.borrow());
    for of in service.into_iter().chain([channel]) {
        let args = [Value::Instance(Some(message))];
        fire(model, of, "MessageReceived", &args);
    }
}

/// `TextChannel:SendAsync`: says something in a channel as the local player, and gives
/// the message. While its `Status` is `Sending` the server has not answered, which the
/// caller waits for. Whatever it is for, a command is not sent as a message.
pub fn send(model: &Model, channel: InstanceId, said: &str, metadata: &str) -> Option<InstanceId> {
    let room = Room::of(&model.borrow());
    let (player, source) = {
        let model = model.borrow();
        let player = local_player(&model)?;
        let source = source(&model, channel, user_of(&model, player));
        (
            player,
            source.filter(|source| model.read(*source).flag("CanSend", true)),
        )
    };
    let number = room.number();
    let mut parts = Parts {
        id: format!("local-{number}"),
        channel,
        source,
        text: said.to_owned(),
        metadata: metadata.to_owned(),
        status: status::SENDING,
        stamp: room.now(),
    };
    let long = said.chars().count() > LONGEST || metadata.chars().count() > LONGEST;
    if source.is_none() || long {
        parts.status = if long {
            parts.text.clear();
            parts.metadata.clear();
            status::TOO_LONG
        } else {
            status::NO_PERMISSION
        };
        let message = shown::make(&mut model.borrow_mut(), &parts);
        room.done.borrow_mut().extend(message);
        explain(model, parts.status);
        return message;
    }
    let word = Word {
        what: words::SEND,
        about: Some(channel),
        details: Details {
            numbers: Vec::new(),
            texts: vec![said.to_owned(), metadata.to_owned(), number.to_string()],
        },
    };
    say(&model.borrow(), player, word);
    fire(model, player, "Chatted", &[Value::string(said), Value::Nil]);

    let commands = matching(&model.borrow(), channel, said);
    let sunk = commands.iter().any(|found| !found.delivers);
    if sunk {
        parts.status = status::SUCCESS;
    }
    let message = shown::make(&mut model.borrow_mut(), &parts)?;
    for found in &commands {
        let told = if found.delivers { &*found.alias } else { said };
        let args = [Value::Instance(source), Value::string(told)];
        fire(model, found.command, "Triggered", &args);
        run(model, &room, channel, found.command, said);
    }
    if sunk {
        room.done.borrow_mut().push_back(message);
        return Some(message);
    }
    room.waiting.borrow_mut().push((number, message));
    show(model, &room, message, channel, Over::New);
    let service = tree::service(&model.borrow());
    if let Some(service) = service {
        let args = [Value::Instance(Some(message))];
        fire(model, service, "SendingMessage", &args);
    }
    Some(message)
}

/// Says why a message was not sent, in the system's channel.
fn explain(model: &Model, why: u32) {
    let (says, of) = match why {
        status::FLOODCHECKED => (
            "You are sending messages too fast. Wait a little.",
            "Floodchecked",
        ),
        status::FILTER_FAILED => ("Your message could not be checked.", "TextFilterFailed"),
        status::TOO_LONG => ("Your message is too long.", "MessageTooLong"),
        status::NO_PERMISSION => return,
        _ => ("Your message could not be sent.", "Unknown"),
    };
    let of = format!("Roblox.MessageStatus.Warning.{of}");
    system(model, says, &of);
}

/// Says something of the chat's own to the local player.
pub fn system(model: &Model, says: &str, metadata: &str) {
    let channel = {
        let model = model.borrow();
        channel(&model, SYSTEM).or_else(|| channel(&model, GENERAL))
    };
    if let Some(channel) = channel {
        display_system_message(model, channel, says, metadata);
    }
}

/// `TextChannel:DisplaySystemMessage`: shows something in a channel to the local player
/// alone, and gives the message.
pub fn display_system_message(
    model: &Model,
    channel: InstanceId,
    says: &str,
    metadata: &str,
) -> Option<InstanceId> {
    let room = Room::of(&model.borrow());
    let parts = Parts {
        id: format!("system-{}", room.number()),
        channel,
        source: None,
        text: says.to_owned(),
        metadata: metadata.to_owned(),
        status: status::SUCCESS,
        stamp: room.now(),
    };
    let message = shown::make(&mut model.borrow_mut(), &parts)?;
    show(model, &room, message, channel, Over::None);
    received(model, message, channel);
    Some(message)
}

/// `TextChatService:DisplayBubble`: shows a bubble over a part or a character to the local
/// player alone, if the game has a chat.
pub fn display_bubble(model: &Model, over: InstanceId, says: &str) {
    if Switches::of(&model.borrow()).left_out.get() {
        return;
    }
    let room = Room::of(&model.borrow());
    let service = tree::service(&model.borrow());
    let made = {
        let mut model = model.borrow_mut();
        let made = model.create_unchecked("TextChatMessage").ok();
        if let Some(made) = made {
            let id = format!("bubble-{}", room.number());
            let _ = model.set_unchecked(made, "MessageId", Value::string(id));
            shown::set_status(&mut model, made, status::SUCCESS);
            shown::write(&mut model, made, says, None);
        }
        made
    };
    let (Some(message), Some(service)) = (made, service) else {
        return;
    };
    shown::bubble_added(model, message, Some(over));
    room.tell(Event::Bubble {
        message,
        over: Some(over),
        again: false,
    });
    let args = [Value::Instance(Some(over)), Value::Instance(Some(message))];
    fire(model, service, "BubbleDisplayed", &args);
}

/// `Chat:Chat`: has a part or a character say something. A server says so to every client.
/// `color` is the number of the `ChatColor` item.
pub fn speak(model: &Model, over: InstanceId, says: &str, color: u32) {
    let chat = model.borrow_mut().create_service("Chat");
    if let Ok(chat) = chat {
        let args = [
            Value::Instance(Some(over)),
            Value::string(says),
            Value::enum_item("ChatColor", color),
        ];
        fire(model, chat, "Chatted", &args);
    }
    if !Room::of(&model.borrow()).serves.get() {
        return display_bubble(model, over, says);
    }
    let model = model.borrow();
    for player in players::all(&model) {
        let word = Word {
            what: words::SPOKEN,
            about: Some(over),
            details: Details {
                numbers: vec![color as f32],
                texts: vec![says.to_owned()],
            },
        };
        say(&model, player, word);
    }
}

/// Takes in what the server said since the last time.
pub fn hear(model: &Model) {
    let heard = take_heard(&model.borrow(), words::is_servers);
    let room = Room::of(&model.borrow());
    for (_, word) in heard {
        let details = &word.details;
        let about = word.about.filter(|about| model.borrow().contains(*about));
        match word.what {
            words::SPOKEN => {
                if let Some(over) = about {
                    speak(model, over, details.text(0), details.number(0) as u32);
                }
            }
            words::ANNOUNCED => announced(model, &room, details.text(0)),
            words::REFUSED => {
                if let Some(message) = answered(&room, details.text(0)) {
                    let why = details.number(0) as u32;
                    shown::set_status(&mut model.borrow_mut(), message, why);
                    room.tell(Event::Line(message));
                    explain(model, why);
                }
            }
            _ => {
                if let Some(channel) = about.filter(|id| is(&model.borrow(), *id, "TextChannel")) {
                    delivered(model, &room, channel, details);
                }
            }
        }
    }
}

/// Shows what the game's host announced, in the chat if the player sees it.
fn announced(model: &Model, room: &Room, text: &str) {
    let shows = {
        let model = model.borrow();
        let switches = Switches::of(&model);
        let hidden = switches.left_out.get() || switches.off.get();
        !hidden && (channel(&model, SYSTEM).or_else(|| channel(&model, GENERAL))).is_some()
    };
    if shows {
        system(model, &tree::plain(text), "PlaceWright.Announcement");
    } else {
        room.announced.borrow_mut().push(text.to_owned());
    }
}

/// The message this client sent under a number, which has its answer now.
fn answered(room: &Room, number: &str) -> Option<InstanceId> {
    let number: u64 = number.parse().ok()?;
    let mut waiting = room.waiting.borrow_mut();
    let at = waiting.iter().position(|(own, _)| *own == number)?;
    Some(waiting.remove(at).1)
}

fn delivered(model: &Model, room: &Room, channel: InstanceId, details: &Details) {
    let user: i64 = details.text(3).parse().unwrap_or(0);
    if let Some(message) = answered(room, details.text(5)) {
        {
            let mut model = model.borrow_mut();
            let source = model.read(message).instance("TextSource");
            shown::set_status(&mut model, message, status::SUCCESS);
            shown::write(&mut model, message, details.text(1), source);
            let id = Value::string(details.text(0));
            let _ = model.set_unchecked(message, "MessageId", id);
        }
        show(model, room, message, channel, Over::Again);
        return received(model, message, channel);
    }
    if room.muted.borrow().contains(&user) {
        return;
    }
    let source = source(&model.borrow(), channel, user);
    let parts = Parts {
        id: details.text(0).to_owned(),
        channel,
        source,
        text: details.text(1).to_owned(),
        metadata: details.text(2).to_owned(),
        status: status::SUCCESS,
        stamp: details.text(4).parse().unwrap_or(0),
    };
    let Some(message) = shown::make(&mut model.borrow_mut(), &parts) else {
        return;
    };
    show(model, room, message, channel, Over::New);
    received(model, message, channel);
}

// ----- The default commands -----

/// The players a name is for: those shown by it, or after an `@` the one who has it.
/// A name that begins those of several is for all of them, unless it is one's whole name.
fn named(model: &DataModel, name: &str) -> Vec<InstanceId> {
    let name = name.trim().to_lowercase();
    let by_user = name.strip_prefix('@');
    let wanted = by_user.unwrap_or(&name).to_owned();
    if wanted.is_empty() {
        return Vec::new();
    }
    let names = |player: InstanceId| {
        let own = model.name(player).unwrap_or_default().to_lowercase();
        let shown = shown_name(model, player).to_lowercase();
        if by_user.is_some() {
            vec![own]
        } else {
            vec![shown, own]
        }
    };
    let all = players::all(model);
    let whole: Vec<InstanceId> = all
        .iter()
        .copied()
        .filter(|player| names(*player).contains(&wanted))
        .collect();
    if !whole.is_empty() {
        return whole;
    }
    let mut begun = all;
    begun.retain(|player| names(*player).iter().any(|own| own.starts_with(&wanted)));
    begun
}

/// Does what a default command is for.
fn run(model: &Model, room: &Room, channel: InstanceId, command: InstanceId, said: &str) {
    let name = model.borrow().name(command).unwrap_or_default();
    let rest = said.split_once(' ').map_or("", |(_, rest)| rest.trim());
    let one = |of: &str| {
        let model = model.borrow();
        let found = named(&model, rest);
        let own = local_player(&model);
        match found[..] {
            [] => Err(format!("Roblox.{of}.Error.PlayerNotFound")),
            [player] if Some(player) == own => Err(format!("Roblox.{of}.Error.CannotMuteSelf")),
            [player] => Ok((user_of(&model, player), shown_name(&model, player))),
            _ => Err(format!("Roblox.{of}.Error.MultipleMatches")),
        }
    };
    let why = |of: &str| match of.rsplit('.').next() {
        Some("PlayerNotFound") => "No player here has that name.",
        Some("CannotMuteSelf") => "You cannot do that to yourself.",
        _ => "More than one player's name begins so.",
    };
    match &*name {
        "RBXClearCommand" => room.tell(Event::Clear),
        "RBXHelpCommand" => {
            let told = DEFAULT.into_iter().filter(|(.., does)| !does.is_empty());
            for (_, first, second, does) in told {
                let or = if second.is_empty() {
                    String::new()
                } else {
                    format!(" or /{second}")
                };
                let line = format!("/{first}{or}: {does}.");
                system(model, &line, "Roblox.Help.Info");
            }
        }
        "RBXVersionCommand" => {
            let says = concat!("The chat is version ", env!("CARGO_PKG_VERSION"), ".");
            system(model, says, "Roblox.Version.Info");
        }
        "RBXMuteCommand" | "RBXUnmuteCommand" => {
            let mutes = &*name == "RBXMuteCommand";
            let of = if mutes { "Mute" } else { "Unmute" };
            match one(of) {
                Err(of) => system(model, why(&of), &of),
                Ok((user, whom)) => {
                    let mut muted = room.muted.borrow_mut();
                    let says = if mutes {
                        muted.insert(user);
                        format!("You no longer see what {} says.", tree::plain(&whom))
                    } else {
                        muted.remove(&user);
                        format!("You see what {} says again.", tree::plain(&whom))
                    };
                    drop(muted);
                    system(model, &says, &format!("Roblox.{of}.Info.Success"));
                }
            }
        }
        "RBXTeamCommand" => {
            let team = {
                let model = model.borrow();
                let own = local_player(&model).and_then(|own| tree::team_channel(&model, own));
                own.and_then(|name| tree::channel(&model, &name))
            };
            match team {
                // Said again, it ends.
                Some(team) if team == channel => room.tell(Event::Target(None)),
                Some(team) => room.tell(Event::Target(Some(team))),
                None => system(
                    model,
                    "You are on no team.",
                    "Roblox.Team.Error.CannotTeamChatIfNotInTeam",
                ),
            }
        }
        "RBXWhisperCommand" => whisper(model, rest),
        "RBXEmoteCommand" => {
            let emote = room.emote.borrow().clone();
            // All that follows is the name, a second space too.
            let name = said.split_once(' ').map_or("", |(_, name)| name);
            let to = Rc::downgrade(model);
            let answer = move |problem| {
                if let (Some(problem), Some(model)) = (problem, to.upgrade()) {
                    no_emote(&model, problem);
                }
            };
            match emote {
                Some(emote) => emote(name, Box::new(answer)),
                None => answer(Some(NoEmote::Unknown)),
            }
        }
        _ => {}
    }
}

/// Tells the player why no emote is played.
fn no_emote(model: &Model, problem: NoEmote) {
    let (says, of) = match problem {
        NoEmote::Unknown => ("There is no emote of that name.", "DoesNotExist"),
        NoEmote::NotOwned => ("You have no emote of that name.", "NotOwnedGeneric"),
        NoEmote::NotOfSixParts => (
            "Your character has no emote of that name. One of fifteen parts may.",
            "SwitchToR15",
        ),
        NoEmote::NotSupported => ("There are no emotes in this game.", "NotSupported"),
        NoEmote::AnimationPlaying => ("You cannot play that emote now.", "AnimationPlaying"),
    };
    system(model, says, &format!("Roblox.Emote.Error.{of}"));
}

fn whisper(model: &Model, whom: &str) {
    let (says, of) = {
        let model = model.borrow();
        let own = local_player(&model);
        let found = named(&model, whom);
        match found[..] {
            [] => ("No player here has that name.", "TargetDoesNotExist"),
            [player] if Some(player) == own => {
                ("You cannot speak to yourself alone.", "CannotWhisperToSelf")
            }
            [player] => {
                let details = Details {
                    numbers: Vec::new(),
                    texts: vec![user_of(&model, player).to_string()],
                };
                let word = Word {
                    what: words::WHISPER,
                    about: None,
                    details,
                };
                if let Some(own) = own {
                    say(&model, own, word);
                }
                let user = user_of(&model, player);
                Room::of(&model).tell(Event::Whisper(user));
                return;
            }
            _ => ("More than one player's name begins so.", "TooManyMatches"),
        }
    };
    system(model, says, &format!("Roblox.Whisper.Error.{of}"));
}

/// The text of a message as the window shows it: who said it, and what.
pub fn line_of(model: &DataModel, message: InstanceId) -> (String, String) {
    (
        text(model, message, "PrefixText"),
        text(model, message, "Text"),
    )
}
