//! `VideoPlayer` as scripts see it, and what each is doing. What it is wired to shows it
//! and is heard: a `VideoDisplay`, and the audio instances.
//!
//! The runtime keeps its time, on a server too, which has each tell of its end. The host
//! says what there is to know of a video once it has it, and decodes its pictures.
//!
//! What a script of the server does crosses as a cue, a property no script sees: how often
//! it was played or paused and which it is, and how often it was sent somewhere and where.
//! A client does the same to its own copy. Each side comes to the end by itself.
//!
//! Members do what Studio was seen to have them do. See `.claude/docs/design/video.md`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use mlua::{Lua, MultiValue, Thread, Value as LuaValue};
use placewright_core::value::asset::canonical;
use placewright_core::video::{sound_of, Facts, PLAYER};
use placewright_core::{sound, DataModel, InstanceId, Value};
use placewright_sound::mix::Voice;

use crate::instance::set_if_changed;
use crate::playback::sound::players::go_on;
use crate::playback::sound::wiring;
use crate::remote::decides;
use crate::runtime::call::{fail, Args};
use crate::runtime::services::{nothing, Does, ServiceMethod};
use crate::runtime::signal::{fire, flush_if_immediate};
use crate::runtime::Shared;

const DID_END: &str = "DidEnd";
const DID_LOOP: &str = "DidLoop";
const PLAY_FAILED: &str = "PlayFailed";

pub(crate) const SIGNALS: (&str, &[&str]) = (PLAYER, &[DID_END, DID_LOOP, PLAY_FAILED]);

pub(crate) const METHODS: &[ServiceMethod] = &[
    (PLAYER, "Play", Does::Answers(play)),
    (PLAYER, "Pause", Does::Answers(pause)),
    (PLAYER, "Unload", Does::Answers(unload)),
];

/// The items of `AssetFetchStatus` that `LoadAsync` gives.
const SUCCESS: u32 = 0;
pub(crate) const FAILURE: u32 = 1;
const LOADING: u32 = 3;

/// The class, the property, and the least and the most it holds.
const RANGES: [(&str, &str, [f64; 2]); 3] = [
    (PLAYER, "PlaybackSpeed", [0.0, 1.0]),
    (PLAYER, "Volume", [0.0, 3.0]),
    (
        placewright_core::video::DISPLAY,
        "VideoTransparency",
        [0.0, 1.0],
    ),
];

/// A video a player loads or has loaded.
#[derive(Clone, Debug, PartialEq)]
pub struct VideoLoaded {
    pub player: InstanceId,
    pub content: Rc<str>,
    /// Where in it the player is, in seconds, once it has loaded.
    pub at: Option<f64>,
}

/// How far a player is with its video.
#[derive(Clone, Debug)]
enum Load {
    /// It was asked for none, or let go of it.
    Idle,
    Coming(Rc<str>),
    Here(Rc<str>, Facts),
    /// It cannot be had.
    Failed,
}

/// What one player is doing.
#[derive(Debug)]
struct Record {
    /// The video it names, as it was last seen to.
    content: Rc<str>,
    load: Load,
    /// Who waits in `LoadAsync`.
    waits: Option<Thread>,
    playing: bool,
    /// Set until the turn after it began: that one shows where it begins.
    begins: bool,
    /// Seconds into the video.
    time: f64,
    /// Another number each time its sound goes on from another place, and that place.
    cue: u64,
    from: f64,
    /// The last word of the server's it followed.
    seen: Word,
}

/// What a server did to a player, as its cue has it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Word {
    /// One more each time it was played or paused, and which it was last.
    turns: u32,
    playing: bool,
    /// One more each time it was sent somewhere, and where.
    moves: u32,
    to: f64,
}

impl Word {
    fn read(model: &DataModel, id: InstanceId) -> Option<Word> {
        let bytes = model.read(id).bytes(sound::CUE)?;
        let bytes: &[u8; 17] = bytes.as_ref().try_into().ok()?;
        let four = |from: usize| u32::from_le_bytes(std::array::from_fn(|i| bytes[from + i]));
        Some(Word {
            turns: four(0),
            playing: bytes[4] != 0,
            moves: four(5),
            to: f64::from_le_bytes(std::array::from_fn(|i| bytes[9 + i])),
        })
    }

    fn write(self) -> Value {
        let mut bytes = Vec::with_capacity(17);
        bytes.extend(self.turns.to_le_bytes());
        bytes.push(u8::from(self.playing));
        bytes.extend(self.moves.to_le_bytes());
        bytes.extend(self.to.to_le_bytes());
        Value::Bytes(bytes.into())
    }
}

/// Every `VideoPlayer` there is.
#[derive(Default)]
pub(crate) struct VideoState {
    records: RefCell<BTreeMap<InstanceId, Record>>,
}

/// Something to be told once nothing is borrowed.
enum News {
    Fire(InstanceId, &'static str, Vec<Value>),
    Answer(Thread, u32),
}

fn status(value: u32) -> Value {
    Value::enum_item("AssetFetchStatus", value)
}

fn content_of(model: &DataModel, id: InstanceId) -> Rc<str> {
    canonical(&model.read(id).content_id("VideoContent")).into()
}

fn in_game(model: &DataModel, id: InstanceId) -> bool {
    model.is_destroyed(id) == Ok(false) && model.is_descendant_of(id, model.root()) == Ok(true)
}

fn speed(model: &DataModel, id: InstanceId) -> f64 {
    let speed = model.read(id).wide_number("PlaybackSpeed", 1.0);
    speed.clamp(0.0, 1.0)
}

impl Record {
    fn new(model: &DataModel, id: InstanceId) -> Record {
        let read = model.read(id);
        Record {
            content: content_of(model, id),
            load: Load::Idle,
            waits: None,
            playing: read.flag("IsPlaying", false),
            begins: true,
            time: read.wide_number("TimePosition", 0.0),
            cue: 0,
            from: 0.0,
            seen: Word::read(model, id).unwrap_or_default(),
        }
    }

    /// Has its sound go on from where it is.
    fn begin(&mut self, shared: &Shared) {
        self.begins = true;
        self.from = self.time.max(0.0);
        self.cue = shared.sound.next_cue();
    }

    fn set_playing(&mut self, shared: &Shared, model: &mut DataModel, id: InstanceId, on: bool) {
        if self.playing == on {
            return;
        }
        self.playing = on;
        if on {
            self.begin(shared);
            if matches!(self.load, Load::Failed) {
                // It is tried again.
                self.load = Load::Idle;
            }
        } else if self.waits.is_none() && matches!(self.load, Load::Coming(_) | Load::Failed) {
            // It was to load only to be played.
            self.load = Load::Idle;
        }
        set_if_changed(model, id, "IsPlaying", Value::Bool(on));
    }

    fn move_to(&mut self, shared: &Shared, time: f64) {
        self.time = time;
        self.begin(shared);
    }

    /// Lets go of its video. As in Studio, nobody is told that it is no longer loaded, and
    /// whoever waits for it waits on.
    fn let_go(&mut self, model: &mut DataModel, id: InstanceId) {
        self.load = Load::Idle;
        self.waits = None;
        let _ = model.set_unchecked_quietly(id, "IsLoaded", Value::Bool(false));
        set_if_changed(model, id, "TimeLength", Value::Number(0.0));
        set_if_changed(model, id, "Resolution", Value::Vector2([0.0; 2]));
    }

    /// Takes the video it names now, if it is another. One that had loaded stops, and
    /// keeps its place.
    fn follow_content(&mut self, shared: &Shared, model: &mut DataModel, id: InstanceId) {
        let content = content_of(model, id);
        if content == self.content {
            return;
        }
        self.content = content;
        match self.load {
            Load::Here(..) => {
                self.set_playing(shared, model, id, false);
                self.let_go(model, id);
            }
            // `LoadAsync` loads what was named when it was called.
            Load::Coming(_) if !self.playing => {}
            _ => self.load = Load::Idle,
        }
    }

    /// Does what the server did since the last look, on a client.
    fn follow_server(&mut self, shared: &Shared, model: &mut DataModel, id: InstanceId) {
        let Some(word) = Word::read(model, id) else {
            return;
        };
        let was = std::mem::replace(&mut self.seen, word);
        if was.moves != word.moves {
            self.move_to(shared, word.to);
            let _ = model.set(id, "TimePosition", Value::Number(word.to));
        }
        if was.turns != word.turns {
            self.set_playing(shared, model, id, word.playing);
        }
    }

    /// Loads what it is to play, and hears what has come of what it loads.
    fn load(
        &mut self,
        (shared, model): (&Shared, &mut DataModel),
        id: InstanceId,
        known: &mut dyn FnMut(&str) -> Option<Result<Facts, ()>>,
        news: &mut Vec<News>,
    ) {
        if matches!(self.load, Load::Idle) && self.playing && !self.content.is_empty() {
            self.load = Load::Coming(Rc::clone(&self.content));
        }
        let Load::Coming(content) = &self.load else {
            return;
        };
        let content = Rc::clone(content);
        let Some(facts) = known(&content) else {
            return;
        };
        let answer = match facts {
            Ok(facts) => {
                let [width, height] = facts.size.map(|side| side as f32);
                set_if_changed(model, id, "Resolution", Value::Vector2([width, height]));
                set_if_changed(model, id, "TimeLength", Value::Number(facts.seconds));
                set_if_changed(model, id, "IsLoaded", Value::Bool(true));
                self.load = Load::Here(content, facts);
                self.begin(shared);
                SUCCESS
            }
            Err(()) => {
                self.load = Load::Failed;
                news.push(News::Fire(id, PLAY_FAILED, vec![status(FAILURE)]));
                FAILURE
            }
        };
        news.extend(self.waits.take().map(|thread| News::Answer(thread, answer)));
    }

    /// Goes on by so many seconds. Out of the game it does too, and nobody is told.
    fn go_on(
        &mut self,
        (shared, model): (&Shared, &mut DataModel),
        id: InstanceId,
        passed: f64,
        inside: bool,
        news: &mut Vec<News>,
    ) {
        let Load::Here(_, Facts { seconds, .. }) = self.load else {
            return;
        };
        if !self.playing {
            return;
        }
        self.time = self.time.max(0.0).min(seconds);
        if !std::mem::take(&mut self.begins) {
            self.time += passed * speed(model, id);
        }
        if self.time >= seconds {
            if seconds > 0.0 && model.read(id).flag("Looping", false) {
                self.time %= seconds;
                self.begin(shared);
                self.begins = false;
                if inside {
                    news.push(News::Fire(id, DID_LOOP, Vec::new()));
                }
            } else {
                self.time = seconds;
                if inside {
                    self.set_playing(shared, model, id, false);
                    news.push(News::Fire(id, DID_END, Vec::new()));
                }
            }
        }
        if inside {
            // As with a sound, no script is told that it goes on.
            let time = Value::Number(self.time);
            let _ = model.set_unchecked_quietly(id, "TimePosition", time);
        }
    }
}

/// Does something to a player, which is kept from then on.
fn with<T>(
    shared: &Shared,
    id: InstanceId,
    act: impl FnOnce(&mut Record, &mut DataModel) -> T,
) -> T {
    let mut model = shared.model.borrow_mut();
    let mut records = shared.video.records.borrow_mut();
    let record = records.entry(id).or_insert_with(|| Record::new(&model, id));
    let before = record.playing;
    let done = act(record, &mut model);
    if record.playing != before {
        leave_word(shared, &mut model, id, |word| {
            word.turns = word.turns.wrapping_add(1);
            word.playing = record.playing;
        });
    }
    done
}

/// Leaves word for the clients, on the side that is to.
fn leave_word(
    shared: &Shared,
    model: &mut DataModel,
    id: InstanceId,
    change: impl FnOnce(&mut Word),
) {
    if decides(shared) {
        let mut word = Word::read(model, id).unwrap_or_default();
        change(&mut word);
        let _ = model.set_unchecked_quietly(id, sound::CUE, word.write());
    }
}

fn send_to(shared: &Shared, model: &mut DataModel, id: InstanceId, record: &mut Record, to: f64) {
    record.move_to(shared, to);
    leave_word(shared, model, id, |word| {
        word.moves = word.moves.wrapping_add(1);
        word.to = to;
    });
}

fn play(_: &Lua, s: &Rc<Shared>, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    with(s, id, |record, model| {
        record.set_playing(s, model, id, true)
    });
    flush_if_immediate(s);
    nothing()
}

fn pause(_: &Lua, s: &Rc<Shared>, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    with(s, id, |record, model| {
        record.set_playing(s, model, id, false)
    });
    flush_if_immediate(s);
    nothing()
}

fn unload(_: &Lua, s: &Rc<Shared>, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    with(s, id, |record, model| {
        record.set_playing(s, model, id, false);
        send_to(s, model, id, record, 0.0);
        let _ = model.set(id, "TimePosition", Value::Number(0.0));
        record.let_go(model, id);
    });
    flush_if_immediate(s);
    nothing()
}

/// `LoadAsync`: gives `Success` once the video has loaded, or `Failure`. Called again
/// before that it gives `Loading` at once.
pub(crate) fn load(lua: &Lua, s: &Rc<Shared>, id: InstanceId) -> mlua::Result<()> {
    if !in_game(&s.model.borrow(), id) {
        return fail("loadAsync cannot be called from VideoPlayer which is not in a DataModel");
    }
    let answer = with(s, id, |record, model| {
        record.follow_content(s, model, id);
        match record.load {
            Load::Here(..) => Some(SUCCESS),
            Load::Coming(_) => Some(LOADING),
            _ if record.content.is_empty() => Some(FAILURE),
            _ => {
                record.load = Load::Coming(Rc::clone(&record.content));
                record.waits = Some(s.waiting_thread(lua));
                None
            }
        }
    });
    if let Some(answer) = answer {
        go_on(lua, s, s.to_lua(lua, &status(answer))?);
    }
    Ok(())
}

/// Does what a property a script set asks for.
pub(crate) fn was_set(shared: &Shared, id: InstanceId, property: &str) {
    if !matches!(property, "TimePosition" | "VideoContent")
        || shared.model.borrow().is_a(id, PLAYER) != Ok(true)
    {
        return;
    }
    with(shared, id, |record, model| {
        if property == "TimePosition" {
            let to = model.read(id).wide_number(property, 0.0);
            send_to(shared, model, id, record, to);
        } else {
            record.follow_content(shared, model, id);
        }
    });
}

/// The value a script's becomes, if it is set beyond the range of its property. What is no
/// number becomes the most, as in Studio.
pub(crate) fn constrained(
    model: &DataModel,
    id: InstanceId,
    property: &str,
    value: &Value,
) -> Option<Value> {
    let Value::Number(number) = value else {
        return None;
    };
    let (_, _, [least, most]) = RANGES
        .iter()
        .find(|(class, name, _)| *name == property && model.is_a(id, class) == Ok(true))?;
    Some(Value::Number(number.min(*most).max(*least)))
}

/// Has `passed` seconds go by for every player.
pub(crate) fn pass(
    shared: &Shared,
    passed: f64,
    known: &mut dyn FnMut(&str) -> Option<Result<Facts, ()>>,
) {
    wiring::update(shared);
    let mut news = Vec::new();
    {
        let mut model = shared.model.borrow_mut();
        let mut records = shared.video.records.borrow_mut();
        let model = &mut *model;
        let server = decides(shared);
        let players: Vec<InstanceId> = model.instances_of(PLAYER).collect();
        records.retain(|id, _| model.is_destroyed(*id) == Ok(false));
        for id in players {
            if model.is_destroyed(id) != Ok(false) {
                continue;
            }
            let record = records.entry(id).or_insert_with(|| Record::new(model, id));
            let inside = in_game(model, id);
            let before = record.playing;
            record.follow_content(shared, model, id);
            if server && record.playing != before {
                leave_word(shared, model, id, |word| {
                    word.turns = word.turns.wrapping_add(1);
                    word.playing = record.playing;
                });
            } else if !server {
                record.follow_server(shared, model, id);
            }
            if inside {
                record.load((shared, model), id, known, &mut news);
            }
            record.go_on((shared, model), id, passed, inside, &mut news);
        }
    }
    for news in news {
        match news {
            News::Fire(id, name, args) => fire(shared, id, name, &args),
            News::Answer(thread, answer) => {
                let lua = shared.lua.try_upgrade();
                let given = lua.and_then(|lua| shared.to_lua(&lua, &status(answer)).ok());
                let given = given.unwrap_or(LuaValue::Nil);
                shared.resume(&thread, vec![LuaValue::Boolean(true), given]);
            }
        }
    }
    flush_if_immediate(shared);
}

/// The videos players load or have loaded.
pub(crate) fn loaded(shared: &Shared) -> Vec<VideoLoaded> {
    let records = shared.video.records.borrow();
    let of = |(&player, record): (&InstanceId, &Record)| {
        let (content, at) = match &record.load {
            Load::Coming(content) => (content, None),
            Load::Here(content, _) => (content, Some(record.time.max(0.0))),
            _ => return None,
        };
        let content = Rc::clone(content);
        Some(VideoLoaded {
            player,
            content,
            at,
        })
    };
    records.iter().filter_map(of).collect()
}

/// The voice of each player that plays and has sound. What it is wired to hears it, and
/// nobody hears one that is not.
pub(crate) fn voices(shared: &Shared, model: &DataModel) -> Vec<(InstanceId, Voice)> {
    let records = shared.video.records.borrow();
    let of = |(&id, record): (&InstanceId, &Record)| {
        let Load::Here(content, facts) = &record.load else {
            return None;
        };
        if !record.playing || !facts.sounds || !in_game(model, id) {
            return None;
        }
        let voice = Voice {
            volume: model.read(id).number("Volume", 1.0).clamp(0.0, 3.0),
            speed: speed(model, id),
            cue: record.cue,
            from: record.from,
            ..Voice::of(sound_of(content))
        };
        Some((id, voice))
    };
    records.iter().filter_map(of).collect()
}
