//! What each `Sound` and `AudioPlayer` is doing: whether it plays, how far into its clip
//! it is, and the cue that has every client do what the server did.
//!
//! A cue says what was last done to a sound, where in it and when. The server keeps it in
//! a property no script sees, which crosses as any other does. A client that is told of
//! another does the same to its own copy; one that has just been given the instance goes on
//! from where the sound has got to by now. From then on each side keeps its own time, and
//! fires its own `Ended`.

use std::rc::Rc;

use mlua::{Lua, Table};
use placewright_core::players::local_player;
use placewright_core::value::asset::canonical;
use placewright_core::{sound, DataModel, InstanceId, Value};

use super::{in_game, is, SoundState, PLAYER, SOUND};
use crate::instance::set_if_changed;
use crate::remote::{decides, session};
use crate::runtime::call::{guard, share_method};
use crate::runtime::signal::{fire, flush_if_immediate};
use crate::runtime::Shared;

/// The methods only a `Sound` has. `Play` and `Stop` are an `AnimationTrack`'s too.
pub(super) const METHODS: [(&str, &str); 4] = [
    ("Play", SOUND),
    ("Stop", SOUND),
    ("Pause", SOUND),
    ("Resume", SOUND),
];

/// The most times one step says a sound went round.
const MOST_LOOPS: i64 = 16;
/// How long ago a sound may have been played for a client just told of it to hear it from
/// where it began, in seconds.
const JUST_NOW: f64 = 2.0;

/// Which of the two an instance is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Sound,
    Player,
}

impl Kind {
    pub(super) fn of(model: &DataModel, id: InstanceId) -> Option<Kind> {
        if is(model, id, SOUND) {
            Some(Kind::Sound)
        } else if is(model, id, PLAYER) {
            Some(Kind::Player)
        } else {
            None
        }
    }

    /// The property that says whether it plays.
    fn playing(self) -> &'static str {
        match self {
            Kind::Sound => "Playing",
            Kind::Player => "IsPlaying",
        }
    }

    fn looped(self) -> &'static str {
        match self {
            Kind::Sound => "Looped",
            Kind::Player => "Looping",
        }
    }

    fn loaded(self) -> &'static str {
        match self {
            Kind::Sound => "IsLoaded",
            Kind::Player => "IsReady",
        }
    }
}

/// What is done to a sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlayedAs {
    Play,
    Pause,
    Resume,
    Stop,
    /// Set by a property, which fires nothing.
    Set,
}

impl PlayedAs {
    const ALL: [PlayedAs; 5] = [
        PlayedAs::Play,
        PlayedAs::Pause,
        PlayedAs::Resume,
        PlayedAs::Stop,
        PlayedAs::Set,
    ];

    fn event(self) -> Option<&'static str> {
        match self {
            PlayedAs::Play => Some("Played"),
            PlayedAs::Pause => Some("Paused"),
            PlayedAs::Resume => Some("Resumed"),
            PlayedAs::Stop => Some("Stopped"),
            PlayedAs::Set => None,
        }
    }
}

/// What was last done to a sound on the server.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cue {
    /// One more each time.
    count: u32,
    done: PlayedAs,
    playing: bool,
    /// The user id of the player whose client did it, or 0.
    by: i64,
    /// Where in the clip it was then, in seconds, and the server's time.
    position: f64,
    at: f64,
}

impl Cue {
    fn read(model: &DataModel, id: InstanceId) -> Option<Cue> {
        let bytes = model.read(id).bytes(sound::CUE)?;
        let bytes: &[u8; 30] = bytes.as_ref().try_into().ok()?;
        let eight = |from: usize| -> [u8; 8] { std::array::from_fn(|i| bytes[from + i]) };
        let finite = |number: f64| if number.is_finite() { number } else { 0.0 };
        Some(Cue {
            count: u32::from_le_bytes(std::array::from_fn(|i| bytes[i])),
            done: *PlayedAs::ALL.get(usize::from(bytes[4]))?,
            playing: bytes[5] != 0,
            by: i64::from_le_bytes(eight(6)),
            position: finite(f64::from_le_bytes(eight(14))),
            at: finite(f64::from_le_bytes(eight(22))),
        })
    }

    fn write(self) -> Value {
        let mut bytes = Vec::with_capacity(30);
        bytes.extend(self.count.to_le_bytes());
        bytes.extend([self.done as u8, u8::from(self.playing)]);
        bytes.extend(self.by.to_le_bytes());
        bytes.extend(self.position.to_le_bytes());
        bytes.extend(self.at.to_le_bytes());
        Value::Bytes(bytes.into())
    }
}

/// A `Play` or `Stop` asked for at a time of the mixer's.
#[derive(Clone, Copy, Debug)]
pub(super) struct Plan {
    pub(super) ticket: i64,
    pub(super) plays: bool,
    pub(super) at: f64,
}

/// What one sound is doing.
#[derive(Debug)]
pub(super) struct Record {
    pub(super) kind: Kind,
    pub(super) playing: bool,
    /// The content it plays, as it was last told.
    pub(super) content: String,
    /// Seconds into its clip, and what the next `Play` starts from: the last place a
    /// script set.
    pub(super) time: f64,
    start: f64,
    /// Another number each time it goes on from another place, and that place.
    pub(super) cue: u64,
    pub(super) from: f64,
    loops: i64,
    /// Whether it was in the game, and its clip there, at the last look.
    pub(super) inside: bool,
    pub(super) loaded: bool,
    /// Whether it has been in the game before.
    known: bool,
    /// Whether this side has looked for a cue of the server's, and the last it followed.
    met: bool,
    seen: Option<u32>,
    /// Set until the length of a clip that began before it was heard of is known.
    late: bool,
    pub(super) plans: Vec<Plan>,
}

/// The parts of a clip a sound plays, in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Regions {
    pub(super) low: f64,
    pub(super) high: f64,
    /// What a loop goes round.
    pub(super) round: [f64; 2],
}

/// The regions of an instance whose clip is so long.
pub(super) fn regions(model: &DataModel, id: InstanceId, length: f64) -> Regions {
    let read = model.read(id);
    let within = |name: &str, [low, high]: [f64; 2]| {
        let [min, max] = read.range(name, [0.0, 60_000.0]).map(f64::from);
        let part = [min.max(low), max.min(high)];
        if min == max || part[1] <= part[0] {
            [low, high]
        } else {
            part
        }
    };
    let whole = [0.0, length];
    if Kind::of(model, id) == Some(Kind::Sound) && !read.flag("PlaybackRegionsEnabled", false) {
        return Regions {
            low: 0.0,
            high: length,
            round: whole,
        };
    }
    let [low, high] = within("PlaybackRegion", whole);
    Regions {
        low,
        high,
        round: within("LoopRegion", [low, high]),
    }
}

fn content_of(model: &DataModel, id: InstanceId) -> String {
    canonical(&model.read(id).content_id("AudioContent"))
}

/// What an event of a `Sound` is given: its `SoundId`, as it was set.
fn id_text(model: &DataModel, id: InstanceId) -> Value {
    Value::string(model.read(id).content_id("AudioContent"))
}

impl Record {
    fn new(model: &DataModel, id: InstanceId, kind: Kind) -> Record {
        let time = model.read(id).wide_number("TimePosition", 0.0);
        Record {
            kind,
            playing: false,
            content: String::new(),
            time,
            start: time,
            cue: 0,
            from: 0.0,
            loops: 0,
            inside: false,
            loaded: false,
            known: false,
            met: false,
            seen: None,
            late: false,
            plans: Vec::new(),
        }
    }

    /// Goes on from a place in the clip.
    fn begin(&mut self, state: &SoundState, from: f64) {
        self.time = from;
        self.from = from;
        self.cue = state.next_cue();
    }

    /// Has its voice wait where it is, to play from there at a time to come.
    pub(super) fn wait_from_here(&mut self, state: &SoundState) {
        self.begin(state, self.time);
    }

    /// Writes where it is and whether it plays into the tree, and has what changed said.
    /// `before` is where it was.
    fn tell(&self, model: &mut DataModel, id: InstanceId, before: f64) {
        if before != self.time {
            let _ = model.set_quietly(id, "TimePosition", Value::Number(before));
        }
        let _ = model.set(id, "TimePosition", Value::Number(self.time));
        self.tell_playing(model, id);
    }

    pub(super) fn tell_playing(&self, model: &mut DataModel, id: InstanceId) {
        let playing = self.playing || self.plans.iter().any(|plan| plan.plays);
        set_if_changed(model, id, self.kind.playing(), Value::Bool(playing));
    }
}

/// Starts keeping an instance that is a sound, if it is not kept yet.
pub(super) fn track(shared: &Shared, id: InstanceId) {
    let model = shared.model.borrow();
    let Some(kind) = Kind::of(&model, id) else {
        return;
    };
    let mut records = shared.sound.records.borrow_mut();
    records
        .entry(id)
        .or_insert_with(|| Record::new(&model, id, kind));
}

/// Leaves word for the clients of what was done to a sound.
fn leave_word(shared: &Shared, model: &mut DataModel, id: InstanceId, done: PlayedAs, by: i64) {
    let records = shared.sound.records.borrow();
    let Some(record) = records.get(&id) else {
        return;
    };
    let cue = Cue {
        count: Cue::read(model, id).map_or(1, |cue| cue.count.wrapping_add(1)),
        done,
        playing: record.playing,
        by,
        position: record.time,
        at: shared.server_time(),
    };
    let _ = model.set_unchecked_quietly(id, sound::CUE, cue.write());
}

/// Does something to a sound and says so: to who listens, and to the other side if it is
/// to hear. `by` is the user id of the player whose client did it, or 0.
pub(super) fn act(shared: &Shared, id: InstanceId, done: PlayedAs, by: i64) {
    track(shared, id);
    let state = &shared.sound;
    let text = {
        let mut model = shared.model.borrow_mut();
        let mut records = state.records.borrow_mut();
        let Some(record) = records.get_mut(&id) else {
            return;
        };
        let before = record.time;
        let content = content_of(&model, id);
        let length = state.lengths.borrow().get(&content).copied();
        let low = regions(&model, id, length.unwrap_or(f64::INFINITY)).low;
        match (done, record.kind) {
            (PlayedAs::Play, Kind::Sound) => {
                let from = std::mem::take(&mut record.start);
                record.begin(state, from.max(low));
                record.playing = true;
            }
            // One that plays plays on.
            (PlayedAs::Play | PlayedAs::Resume, _) => {
                if !record.playing {
                    record.begin(state, record.time.max(low));
                    record.playing = true;
                }
            }
            (PlayedAs::Stop, Kind::Sound) => {
                record.playing = false;
                record.loops = 0;
                record.time = 0.0;
                record.start = 0.0;
            }
            (PlayedAs::Stop | PlayedAs::Pause, _) => record.playing = false,
            (PlayedAs::Set, _) => {}
        }
        record.late = false;
        record.tell(&mut model, id, before);
        drop(records);
        if decides(shared) {
            leave_word(shared, &mut model, id, done, by);
        }
        id_text(&model, id)
    };
    if let (Some(event), Some(Kind::Sound)) = (done.event(), kind_of(shared, id)) {
        fire(shared, id, event, &[text]);
    }
}

fn kind_of(shared: &Shared, id: InstanceId) -> Option<Kind> {
    Kind::of(&shared.model.borrow(), id)
}

/// Does what a property a script set asks for.
pub(super) fn was_set(shared: &Shared, id: InstanceId, property: &str) {
    if kind_of(shared, id).is_none() {
        return;
    }
    track(shared, id);
    let state = &shared.sound;
    let mut model = shared.model.borrow_mut();
    let changed = {
        let mut records = state.records.borrow_mut();
        let Some(record) = records.get_mut(&id) else {
            return;
        };
        let read = model.read(id);
        if property == "TimePosition" {
            let to = read.wide_number(property, 0.0);
            record.start = to;
            record.begin(state, to);
            true
        } else {
            let playing = read.flag(property, false);
            let changed = playing != record.playing;
            if changed && playing {
                record.begin(state, record.time);
            }
            record.playing = playing;
            changed
        }
    };
    if changed && decides(shared) {
        leave_word(shared, &mut model, id, PlayedAs::Set, 0);
    }
}

/// Something a look at a sound found out, to be told once nothing is borrowed: an event
/// to fire, or none for word to leave the clients that it plays or not.
type News = (InstanceId, Option<&'static str>, Vec<Value>);

/// Follows what the server did to a sound since the last look, on a client.
fn follow(
    shared: &Shared,
    model: &mut DataModel,
    id: InstanceId,
    record: &mut Record,
) -> Option<PlayedAs> {
    // What was done to it before it came here is not news.
    let first = !std::mem::replace(&mut record.met, true);
    let cue = Cue::read(model, id)?;
    if record.seen.replace(cue.count) == Some(cue.count) {
        return None;
    }
    let own =
        local_player(model).is_some_and(|player| model.read(player).whole("UserId", 0) == cue.by);
    if own && cue.by != 0 && !first {
        return None;
    }
    let before = record.time;
    let on = model.read(id).flag(record.kind.playing(), false);
    let passed = (shared.server_time() - cue.at).max(0.0);
    let speed = model.read(id).wide_number("PlaybackSpeed", 1.0);
    record.playing = cue.playing && (on || !first);
    let mut position = cue.position;
    if record.playing && (record.kind == Kind::Player || (first && passed > JUST_NOW)) {
        position += passed * speed;
        record.late = first;
    }
    record.start = if cue.done == PlayedAs::Set {
        position
    } else {
        0.0
    };
    if cue.done == PlayedAs::Stop && record.kind == Kind::Sound {
        record.loops = 0;
    }
    record.begin(&shared.sound, position);
    record.tell(model, id, before);
    (!first).then_some(cue.done)
}

/// Brings what is kept of one sound in line with the tree. Returns false for one that is
/// gone for good.
fn look(
    shared: &Shared,
    model: &mut DataModel,
    id: InstanceId,
    record: &mut Record,
    news: &mut Vec<News>,
) -> bool {
    let state = &shared.sound;
    if !model.contains(id) || model.is_destroyed(id) != Ok(false) {
        return false;
    }
    let inside = in_game(model, id);
    let entered = inside && !record.inside;
    if entered {
        record.begin(state, record.time);
    }
    record.inside = inside;
    if !inside {
        if record.loaded {
            record.loaded = false;
            set_if_changed(model, id, record.kind.loaded(), Value::Bool(false));
        }
        return true;
    }
    let content = content_of(model, id);
    if content != record.content {
        if !record.content.is_empty() {
            let before = record.time;
            record.start = 0.0;
            record.begin(state, 0.0);
            record.tell(model, id, before);
        }
        record.content = content;
        record.loaded = false;
        set_if_changed(model, id, record.kind.loaded(), Value::Bool(false));
        set_if_changed(model, id, "TimeLength", Value::Number(0.0));
    }
    let server = decides(shared);
    if !server {
        if let Some(event) = follow(shared, model, id, record).and_then(PlayedAs::event) {
            if record.kind == Kind::Sound {
                news.push((id, Some(event), vec![id_text(model, id)]));
            }
        }
    }
    let read = model.read(id);
    let on = read.flag(record.kind.playing(), false);
    let planned = record.plans.iter().any(|plan| plan.plays);
    let starts_itself = entered
        && !std::mem::replace(&mut record.known, true)
        && record.kind == Kind::Player
        && read.flag("AutoPlay", false)
        && Cue::read(model, id).is_none()
        && !record.playing;
    if starts_itself {
        record.begin(state, record.time);
        record.playing = true;
        record.tell(model, id, record.time);
        if server {
            news.push((id, None, Vec::new()));
        }
    } else if on != record.playing && !planned {
        if on {
            // Set in the file, by a copy, or before it was kept.
            record.playing = true;
            record.begin(state, record.time);
            if server {
                news.push((id, None, Vec::new()));
            }
        } else if record.seen.is_some() {
            // The server's came to its end; this side's goes on to its own.
            let _ = model.set_unchecked_quietly(id, record.kind.playing(), Value::Bool(true));
        } else {
            record.playing = false;
        }
    }
    let read = model.read(id);
    if record.kind == Kind::Sound
        || record.playing
        || !record.plans.is_empty()
        || read.flag("AutoLoad", true)
    {
        state.ask(&record.content);
    }
    let length = state.lengths.borrow().get(&record.content).copied();
    if let Some(length) = length.filter(|_| !record.loaded) {
        record.loaded = true;
        set_if_changed(model, id, "TimeLength", Value::Number(length));
        set_if_changed(model, id, record.kind.loaded(), Value::Bool(true));
        if record.kind == Kind::Sound {
            news.push((id, Some("Loaded"), vec![id_text(model, id)]));
        }
        if std::mem::take(&mut record.late) {
            catch_up(state, model, id, record, length);
        }
    }
    true
}

/// Has a sound that began long before this side heard of it be where it is by now.
fn catch_up(
    state: &SoundState,
    model: &mut DataModel,
    id: InstanceId,
    record: &mut Record,
    length: f64,
) {
    let Regions { high, round, .. } = regions(model, id, length);
    if model.read(id).flag(record.kind.looped(), false) {
        if record.time >= round[1] {
            let time = round[0] + (record.time - round[1]) % (round[1] - round[0]).max(1e-3);
            record.begin(state, time);
        }
    } else if record.time >= high {
        record.playing = false;
        record.begin(state, 0.0);
        record.tell(model, id, 0.0);
    }
}

/// Brings what is kept of every sound in line with the tree.
pub(super) fn reconcile(shared: &Shared) {
    let mut news = Vec::new();
    {
        let mut model = shared.model.borrow_mut();
        let mut records = shared.sound.records.borrow_mut();
        records.retain(|id, record| look(shared, &mut model, *id, record, &mut news));
    }
    tell_all(shared, news);
}

fn tell_all(shared: &Shared, news: Vec<News>) {
    for (id, name, args) in news {
        match name {
            Some(name) => fire(shared, id, name, &args),
            None => leave_word(shared, &mut shared.model.borrow_mut(), id, PlayedAs::Set, 0),
        }
    }
}

/// Lets `dt` seconds pass for every sound that plays and whose clip has loaded. One that
/// reaches its end goes round again if it is looped; otherwise it stops and fires `Ended`.
pub(super) fn advance(shared: &Shared, dt: f64) {
    let state = &shared.sound;
    let mut news: Vec<News> = Vec::new();
    {
        let now = state.mixer.get().now();
        let server = decides(shared);
        let lengths = state.lengths.borrow();
        let motion = state.motion.borrow();
        let mut model = shared.model.borrow_mut();
        let mut records = state.records.borrow_mut();
        for (&id, record) in records.iter_mut() {
            let mut passed = dt;
            // What was asked for by a time of the mixer's comes to pass within the step.
            while let Some(at) = record.plans.iter().position(|plan| plan.at <= now) {
                let plan = record.plans.remove(at);
                let over = (now - plan.at).clamp(0.0, dt);
                if plan.plays && !record.playing {
                    // The voice waits for the time with the cue it has.
                    record.playing = true;
                    passed = over;
                } else if !plan.plays && record.playing {
                    let speed = speed(&model, &motion, id);
                    if record.inside && record.loaded {
                        record.time += (dt - over) * speed;
                    }
                    record.playing = false;
                }
                record.tell_playing(&mut model, id);
                if server {
                    news.push((id, None, Vec::new()));
                }
            }
            if !record.playing || !record.inside {
                continue;
            }
            let Some(&length) = lengths.get(&record.content) else {
                continue;
            };
            let looped = model.read(id).flag(record.kind.looped(), false);
            let Regions { high, round, .. } = regions(&model, id, length);
            record.time += passed * speed(&model, &motion, id);
            if looped && length > 0.0 {
                let around = (round[1] - round[0]).max(1e-3);
                let over = record.time - round[1];
                if over < 0.0 {
                    continue;
                }
                let times = (over / around) as i64 + 1;
                record.time = round[0] + over % around;
                for _ in 0..times.min(MOST_LOOPS) {
                    record.loops += 1;
                    news.push(match record.kind {
                        Kind::Sound => {
                            let args = vec![id_text(&model, id), Value::Int(record.loops)];
                            (id, Some("DidLoop"), args)
                        }
                        Kind::Player => (id, Some("Looped"), Vec::new()),
                    });
                }
            } else if record.time >= high {
                let before = record.time;
                record.time = 0.0;
                record.start = 0.0;
                record.playing = false;
                record.tell(&mut model, id, before);
                let args = match record.kind {
                    Kind::Sound => vec![id_text(&model, id)],
                    Kind::Player => Vec::new(),
                };
                news.push((id, Some("Ended"), args));
            }
        }
    }
    tell_all(shared, news);
}

/// How fast a sound goes through its clip.
pub(super) fn speed(model: &DataModel, motion: &super::space::Motion, id: InstanceId) -> f64 {
    let own = model.read(id).wide_number("PlaybackSpeed", 1.0);
    own.clamp(0.0, 20.0) * motion.pitch(id)
}

/// Does to a sound what a client says its script did, as the server.
pub(crate) fn play_for_client(shared: &Shared, id: InstanceId, done: PlayedAs, user: i64) {
    if kind_of(shared, id) == Some(Kind::Sound) {
        act(shared, id, done, user);
    }
}

/// Adds the methods of `Sound` to the method table the glue wraps. It comes after the
/// animation's, whose `Play` and `Stop` it shares.
pub(super) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;
    for (name, done) in [
        ("Play", PlayedAs::Play),
        ("Stop", PlayedAs::Stop),
        ("Pause", PlayedAs::Pause),
        ("Resume", PlayedAs::Resume),
    ] {
        let s = shared.clone();
        let mine = guard(lua, name, move |_, args| {
            let id = args.this_of(&s, SOUND)?;
            session::sound_played(&s, id, done);
            act(&s, id, done, 0);
            flush_if_immediate(&s);
            Ok(())
        })?;
        share_method(lua, shared, &methods, name, vec![SOUND], mine)?;
    }
    Ok(())
}
