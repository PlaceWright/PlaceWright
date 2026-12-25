//! The server's side: the channels and commands of a place, who is in each channel, and
//! what becomes of what players say.

use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use placewright_core::players;
use placewright_core::word::{say, take_heard, Details, Word};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_gui::build::put;

use crate::commands::{matching, DEFAULT};
use crate::tree::{
    channel, channel_of_team, channels, config, is, player_with, service, shown_name, source,
    sources, team_channel, text, user_of, GENERAL, SYSTEM, TEAM, WHISPER,
};
use crate::{shown, status, words, Hooks, Model, Room, Unfiltered, LONGEST};

/// How many messages a player may send in how many seconds.
const MOST_SENT: usize = 7;
const SPAN: f64 = 15.0;

/// A message that waits for the filter.
struct Pending {
    number: u64,
    sender: InstanceId,
    channel: InstanceId,
    /// What the sender knows it as.
    local: String,
    metadata: String,
    stamp: i64,
    /// The players who may read it, the sender with them.
    to: Vec<InstanceId>,
    message: InstanceId,
}

#[derive(Default)]
pub struct Answering {
    /// The players in the default channels, and the team channel each is in.
    known: Vec<(InstanceId, i64, Option<String>)>,
    teams: Vec<String>,
    /// When each player last sent something.
    sent: HashMap<InstanceId, VecDeque<f64>>,
    pending: Vec<Pending>,
    /// What the filter answered.
    answers: Rc<std::cell::RefCell<HashMap<u64, Result<String, String>>>>,
}

fn folder(model: &mut DataModel, name: &str) -> Option<InstanceId> {
    let service = service(model)?;
    match model.find_first_child(service, name).ok()? {
        Some(there) => Some(there),
        None => put(model, Some(service), "Folder", name, &[]),
    }
}

/// Makes a channel among the default ones, or gives the one there is.
fn default_channel(model: &mut DataModel, name: &str) -> Option<InstanceId> {
    let folder = folder(model, "TextChannels")?;
    let made = match model.find_first_child(folder, name).ok()? {
        Some(there) => there,
        None => put(model, Some(folder), "TextChannel", name, &[])?,
    };
    let _ = model.set_unchecked(made, "IsDefaultTextChannel", Value::Bool(true));
    Some(made)
}

fn makes_channels(model: &DataModel) -> bool {
    service(model).is_some_and(|id| model.read(id).flag("CreateDefaultTextChannels", true))
}

/// Has this side keep the chat of its game: it makes what a place has by default, before
/// any script runs, and answers players in [`step`].
pub fn serve(model: &mut DataModel) {
    let Ok(service) = model.create_service("TextChatService") else {
        return;
    };
    Room::of(model).serves.set(true);
    for class in [
        "ChatWindowConfiguration",
        "ChatInputBarConfiguration",
        "BubbleChatConfiguration",
        "ChannelTabsConfiguration",
    ] {
        if config(model, class).is_none() {
            put(model, Some(service), class, class, &[]);
        }
    }
    if makes_channels(model) {
        default_channel(model, GENERAL);
        default_channel(model, SYSTEM);
    }
    if model.read(service).flag("CreateDefaultCommands", true) {
        let Some(folder) = folder(model, "TextChatCommands") else {
            return;
        };
        for (name, first, second, does) in DEFAULT {
            if model.find_first_child(folder, name) != Ok(None) {
                continue;
            }
            let alias = |word: &str| match word {
                "" => Value::string(""),
                word => Value::string(format!("/{word}")),
            };
            let aliases = [
                ("PrimaryAlias", alias(first)),
                ("SecondaryAlias", alias(second)),
                // There is no console to open: the command is the place's to answer.
                ("AutocompleteVisible", Value::Bool(!does.is_empty())),
            ];
            put(model, Some(folder), "TextChatCommand", name, &aliases);
        }
    }
}

/// `TextChannel:AddUserAsync`: the `TextSource` of a user in a channel, and whether it is
/// new. None for a user who is not here.
pub fn add_user(
    model: &mut DataModel,
    channel: InstanceId,
    user: i64,
) -> Option<(InstanceId, bool)> {
    if let Some(there) = source(model, channel, user) {
        return Some((there, false));
    }
    let name = shown_name(model, player_with(model, user)?);
    let made = model.create_unchecked("TextSource").ok()?;
    let _ = model.set(made, "Name", Value::string(name));
    let _ = model.set_unchecked(made, "UserId", Value::Int(user));
    let _ = model.set_unchecked(made, "CanSend", Value::Bool(true));
    model.set_parent(made, Some(channel)).ok()?;
    Some((made, true))
}

/// `TextChannel:SetDirectChatRequester`. Everyone here may speak to everyone, so it keeps
/// nobody from a message.
pub fn set_direct_requester(model: &mut DataModel, channel: InstanceId, player: InstanceId) {
    let _ = model.set_unchecked(
        channel,
        "DirectChatRequester",
        Value::Instance(Some(player)),
    );
    if sources(model, channel).is_empty() {
        let user = user_of(model, player);
        add_user(model, channel, user);
    }
}

fn leave(model: &mut DataModel, channel: Option<InstanceId>, user: i64) {
    let source = channel.and_then(|channel| source(model, channel, user));
    if let Some(source) = source {
        let _ = model.destroy(source);
    }
}

impl Answering {
    /// Keeps the players in the channels they belong in as they come, go and change team.
    /// Whom a script took out of one stays out.
    fn seat(&mut self, model: &mut DataModel) {
        let now: Vec<(InstanceId, i64, Option<String>)> = players::all(model)
            .into_iter()
            .map(|player| (player, user_of(model, player), team_channel(model, player)))
            .collect();
        let teams = model.service("Teams").map(|teams| model.children(teams));
        let mut teams: Vec<String> = teams
            .and_then(Result::ok)
            .unwrap_or_default()
            .into_iter()
            .filter(|team| is(model, *team, "Team"))
            .map(|team| channel_of_team(model, team))
            .collect();
        teams.sort_unstable();
        teams.dedup();
        let makes = makes_channels(model);
        if teams != self.teams {
            for name in teams.iter().filter(|_| makes) {
                default_channel(model, name);
            }
            for gone in self.teams.iter().filter(|name| !teams.contains(name)) {
                if let Some(channel) = channel(model, gone) {
                    let _ = model.destroy(channel);
                }
            }
            self.teams = teams;
        }
        if now == self.known {
            return;
        }
        let known = std::mem::replace(&mut self.known, now.clone());
        for (player, user, _) in &known {
            if now.iter().any(|(there, _, _)| there == player) {
                continue;
            }
            self.sent.remove(player);
            for channel in channels(model) {
                leave(model, Some(channel), *user);
            }
        }
        for (player, user, team) in now {
            let was = known.iter().find(|(there, _, _)| *there == player);
            if was.is_none() {
                for channel in channels(model) {
                    let name = model.name(channel).unwrap_or_default();
                    let read = model.read(channel);
                    let whole = read.flag("IsDefaultTextChannel", false)
                        && (&*name == GENERAL || &*name == SYSTEM);
                    if !whole && !read.flag("AddPlayersOnJoin", false) {
                        continue;
                    }
                    let made = add_user(model, channel, user);
                    if let Some((source, _)) = made.filter(|_| whole && &*name == SYSTEM) {
                        let _ = model.set(source, "CanSend", Value::Bool(false));
                    }
                }
            }
            let before = was.and_then(|(_, _, team)| team.clone());
            if before != team {
                let old = before.and_then(|name| channel(model, &name));
                leave(model, old, user);
                if let Some(new) = team.and_then(|name| channel(model, &name)) {
                    add_user(model, new, user);
                }
            }
        }
    }

    /// Whether a player may send something more now.
    fn may_send(&mut self, player: InstanceId, now: f64) -> bool {
        let sent = self.sent.entry(player).or_default();
        while sent.front().is_some_and(|at| now - at > SPAN) {
            sent.pop_front();
        }
        let may = sent.len() < MOST_SENT;
        if may {
            sent.push_back(now);
        }
        may
    }
}

/// Answers what players said since the last time, on a side that [`serve`]s the chat.
/// Whoever steps the simulation calls it after each step, with nothing borrowed.
pub fn step(model: &Model, dt: f32) {
    let room = Room::of(&model.borrow());
    room.time.set(room.time.get() + f64::from(dt));
    if !room.serves.get() {
        return;
    }
    // Taken out meanwhile: a place's function may do anything.
    let mut answering = room.answering.take();
    answering.seat(&mut model.borrow_mut());
    let heard = take_heard(&model.borrow(), words::is_clients);
    for (from, word) in heard {
        let Some(player) = from else {
            continue;
        };
        if word.what == words::WHISPER {
            whisper(&mut model.borrow_mut(), player, &word);
        } else {
            take(model, &room, &mut answering, player, &word);
        }
    }
    deliver(model, &room, &mut answering);
    *room.answering.borrow_mut() = answering;
}

/// A player asks to speak to another alone.
fn whisper(model: &mut DataModel, player: InstanceId, word: &Word) {
    let Ok(other) = word.details.text(0).parse::<i64>() else {
        return;
    };
    let user = user_of(model, player);
    if user == other || player_with(model, other).is_none() || !makes_channels(model) {
        return;
    }
    let (low, high) = (user.min(other), user.max(other));
    let name = format!("{WHISPER}{low}_{high}");
    let made = channel(model, &name).or_else(|| default_channel(model, &name));
    if let Some(made) = made {
        for user in [user, other] {
            add_user(model, made, user);
        }
    }
}

fn refuse(model: &DataModel, player: InstanceId, channel: InstanceId, local: &str, why: u32) {
    let word = Word {
        what: words::REFUSED,
        about: Some(channel),
        details: Details {
            numbers: vec![why as f32],
            texts: vec![local.to_owned()],
        },
    };
    say(model, player, word);
}

/// The one other player in a whisper's channel.
fn other_in(model: &DataModel, channel: InstanceId, user: i64) -> Option<InstanceId> {
    let name = model.name(channel).ok()?;
    if !name.starts_with(WHISPER) {
        return None;
    }
    let all = sources(model, channel);
    let mut others = all
        .into_iter()
        .map(|source| user_of(model, source))
        .filter(|other| *other != user);
    player_with(model, others.next()?)
}

/// A player sent something to a channel.
fn take(model: &Model, room: &Room, answering: &mut Answering, player: InstanceId, word: &Word) {
    let details = &word.details;
    let (said, metadata, local) = (details.text(0), details.text(1), details.text(2));
    let Some(channel) = word.about else {
        return;
    };
    let (user, sender) = {
        let model = model.borrow();
        let here = is(&model, channel, "TextChannel")
            && service(&model).is_some_and(|top| model.is_descendant_of(channel, top) == Ok(true));
        let user = user_of(&model, player);
        let source = source(&model, channel, user).filter(|_| here);
        let source = source.filter(|source| model.read(*source).flag("CanSend", true));
        let Some(source) = source else {
            return refuse(&model, player, channel, local, status::NO_PERMISSION);
        };
        if said.chars().count() > LONGEST || metadata.chars().count() > LONGEST {
            return refuse(&model, player, channel, local, status::TOO_LONG);
        }
        (user, source)
    };
    if !answering.may_send(player, room.time.get()) {
        return refuse(
            &model.borrow(),
            player,
            channel,
            local,
            status::FLOODCHECKED,
        );
    }
    {
        let mut model = model.borrow_mut();
        let to = other_in(&model, channel, user);
        let to = to.map_or(Value::Nil, |to| Value::Instance(Some(to)));
        model.fire_named(player, "Chatted", &[Value::string(said), to]);
    }
    let commands = matching(&model.borrow(), channel, said);
    for found in &commands {
        let told = if found.delivers { &*found.alias } else { said };
        let args = [Value::Instance(Some(sender)), Value::string(told)];
        let mut model = model.borrow_mut();
        model.fire_named(found.command, "Triggered", &args);
    }
    if commands.iter().any(|found| !found.delivers) {
        return;
    }

    let number = room.number();
    let stamp = room.now();
    let made = shown::Parts {
        id: format!("{user}-{number}"),
        channel,
        source: Some(sender),
        text: said.to_owned(),
        metadata: metadata.to_owned(),
        status: status::SENDING,
        stamp,
    };
    let Some(message) = shown::make(&mut model.borrow_mut(), &made) else {
        return;
    };
    // The place says who may read it, and always its sender.
    let hooks = Hooks::of(&model.borrow(), channel);
    let call = hooks.deliver.borrow().clone();
    let all = sources(&model.borrow(), channel);
    let mut to = Vec::new();
    for source in all {
        let reader = {
            let model = model.borrow();
            player_with(&model, user_of(&model, source))
        };
        let Some(reader) = reader else {
            continue;
        };
        let may = call.as_ref().is_none_or(|call| call(message, source));
        if may || reader == player {
            to.push(reader);
        }
    }
    let reads = {
        let model = model.borrow();
        let mut others = to.iter().filter(|reader| **reader != player);
        let one = others.next().filter(|_| others.next().is_none());
        one.map(|one| user_of(&model, *one))
    };
    answering.pending.push(Pending {
        number,
        sender: player,
        channel,
        local: local.to_owned(),
        metadata: metadata.to_owned(),
        stamp,
        to,
        message,
    });
    let filter = room.filter.borrow().clone();
    match filter {
        None => {
            let mut answers = answering.answers.borrow_mut();
            answers.insert(number, Ok(said.to_owned()));
        }
        Some(filter) => {
            let answers = Rc::clone(&answering.answers);
            let asked = Unfiltered {
                text: said,
                from: user,
                to: reads,
            };
            let answer = move |answer| {
                answers.borrow_mut().insert(number, answer);
            };
            filter(asked, Box::new(answer));
        }
    }
}

/// Sends on what the filter answered. What a player says comes in the order it was said.
fn deliver(model: &Model, room: &Room, answering: &mut Answering) {
    if answering.pending.is_empty() {
        return;
    }
    let mut waits: Vec<InstanceId> = Vec::new();
    let mut left = Vec::new();
    for pending in std::mem::take(&mut answering.pending) {
        let answer = if waits.contains(&pending.sender) {
            None
        } else {
            answering.answers.borrow_mut().remove(&pending.number)
        };
        let Some(answer) = answer else {
            waits.push(pending.sender);
            left.push(pending);
            continue;
        };
        room.done.borrow_mut().push_back(pending.message);
        let model = model.borrow();
        if !model.contains(pending.channel) || !model.contains(pending.sender) {
            continue;
        }
        let Ok(filtered) = answer else {
            let why = status::FILTER_FAILED;
            refuse(&model, pending.sender, pending.channel, &pending.local, why);
            continue;
        };
        let user = user_of(&model, pending.sender);
        for reader in pending.to {
            if !model.contains(reader) {
                continue;
            }
            let own = reader == pending.sender;
            let local = if own { &*pending.local } else { "" };
            let texts = vec![
                text(&model, pending.message, "MessageId"),
                filtered.clone(),
                pending.metadata.clone(),
                user.to_string(),
                pending.stamp.to_string(),
                local.to_owned(),
            ];
            let word = Word {
                what: words::DELIVER,
                about: Some(pending.channel),
                details: Details {
                    numbers: Vec::new(),
                    texts,
                },
            };
            say(&model, reader, word);
        }
    }
    answering.pending = left;
}

/// Whether a channel is one that a team has.
pub fn is_of_team(name: &str) -> bool {
    name.starts_with(TEAM)
}
