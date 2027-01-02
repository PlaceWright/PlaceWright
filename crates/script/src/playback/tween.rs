//! `TweenService`, the `Tween`s it makes, and the older `TweenPosition`, `TweenSize`
//! and `TweenSizeAndPosition` of a `GuiObject`.
//!
//! A tween moves with simulated time, once a step, right after the time has moved on
//! and before any waiting thread is resumed. So a thread that waited as long as a tween
//! takes finds it at its goal. Its values go through the tree's own `set`, with its
//! change signals. The curves and the arithmetic are the core's.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::damp::{smooth_damp, smooth_damp_frame, Damping};
use placewright_core::easing::ease;
use placewright_core::tween::{can_tween, interpolate, TweenInfo};
use placewright_core::{InstanceId, Signal, Value};

use crate::runtime::call::{cannot_cast, fail, guard, missing, or_fail, share_method, Args};
use crate::runtime::signal::{self, flush_if_immediate};
use crate::runtime::task::Task;
use crate::runtime::Shared;
use crate::values::value_types::{direction_arg, style_arg};
use crate::values::{from_lua, script_type_name};

const SERVICE: &str = "TweenService";
const TWEEN: &str = "TweenBase";
const GUI: &str = "GuiObject";

/// The methods only some classes have. `Play` and `Pause` are a `Sound`'s too.
pub(crate) const METHODS: [(&str, &str); 9] = [
    ("Create", SERVICE),
    ("GetValue", SERVICE),
    ("SmoothDamp", SERVICE),
    ("Play", TWEEN),
    ("Pause", TWEEN),
    ("Cancel", TWEEN),
    ("TweenPosition", GUI),
    ("TweenSize", GUI),
    ("TweenSizeAndPosition", GUI),
];

/// The signal a tween fires, and the class.
pub(crate) const SIGNALS: (&str, &[&str]) = (TWEEN, &["Completed"]);

/// How many tweens there are before the first look for ones nobody can play again.
const FIRST_SWEEP: usize = 64;

/// Where a tween is in its life: the items of `PlaybackState`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Playback {
    Begin = 0,
    Delayed = 1,
    Playing = 2,
    Paused = 3,
    Completed = 4,
    Cancelled = 5,
}

impl Playback {
    /// Whether the tween moves on with each step.
    fn is_active(self) -> bool {
        matches!(self, Playback::Delayed | Playback::Playing)
    }

    fn item(self) -> Value {
        Value::enum_item("PlaybackState", self as u32)
    }
}

/// What to do when a tween ends. It is told whether the tween got to its end.
pub(crate) type Done = Box<dyn FnOnce(&Rc<Shared>, bool)>;

struct Tween {
    /// The `Tween` scripts hold, if a script made this one with `Create`.
    instance: Option<InstanceId>,
    target: InstanceId,
    info: TweenInfo,
    /// The properties and their goals, by name.
    goals: Vec<(String, Value)>,
    /// What each property was when this tween last started to move.
    starts: Vec<Value>,
    playback: Playback,
    /// The simulated time it was played at. While it is paused, the seconds that had
    /// passed since then.
    since: f64,
    done: Option<Done>,
}

/// Every tween of one runtime.
#[derive(Default)]
pub(crate) struct TweenState {
    tweens: RefCell<BTreeMap<u64, Tween>>,
    by_instance: RefCell<HashMap<InstanceId, u64>>,
    /// The tweens that move, in the order they were played.
    active: RefCell<Vec<u64>>,
    last: Cell<u64>,
    sweep_at: Cell<usize>,
    /// How long the step or frame that runs is, for `SmoothDamp`.
    length: Cell<f64>,
}

impl TweenState {
    /// Tells how long the step or frame that begins is.
    pub(crate) fn begin(&self, seconds: f64) {
        self.length.set(seconds);
    }

    /// Whether any tween moves with the next step.
    pub(crate) fn is_active(&self) -> bool {
        !self.active.borrow().is_empty()
    }

    fn add(&self, tween: Tween) -> u64 {
        let id = self.last.get() + 1;
        self.last.set(id);
        if let Some(instance) = tween.instance {
            self.by_instance.borrow_mut().insert(instance, id);
        }
        self.tweens.borrow_mut().insert(id, tween);
        id
    }

    fn remove(&self, id: u64) {
        let removed = self.tweens.borrow_mut().remove(&id);
        if let Some(instance) = removed.and_then(|tween| tween.instance) {
            self.by_instance.borrow_mut().remove(&instance);
        }
        self.active.borrow_mut().retain(|active| *active != id);
    }

    fn playback(&self, id: u64) -> Option<Playback> {
        self.tweens.borrow().get(&id).map(|tween| tween.playback)
    }
}

// ----- Playing -----

/// Starts moving properties of an instance to their goals, as a script's
/// `TweenService:Create(..):Play()` does but with no `Tween` for it. `done` is called at
/// a resumption point once it has ended or been cancelled. Fails, in the words a script
/// would see, for a property the instance does not have or a goal of the wrong type.
pub(crate) fn start(
    shared: &Shared,
    target: InstanceId,
    info: TweenInfo,
    goals: Vec<(String, Value)>,
    done: Option<Done>,
) -> mlua::Result<()> {
    let goals = check_goals(shared, target, goals)?;
    let id = shared.tweens.add(Tween {
        instance: None,
        target,
        info,
        goals,
        starts: Vec::new(),
        playback: Playback::Begin,
        since: 0.0,
        done,
    });
    play(shared, id);
    Ok(())
}

/// Whether a tween is moving a property of the instance, or waits to.
pub(crate) fn is_tweening(shared: &Shared, target: InstanceId) -> bool {
    let tweens = shared.tweens.tweens.borrow();
    let active = shared.tweens.active.borrow();
    active
        .iter()
        .filter_map(|id| tweens.get(id))
        .any(|tween| tween.target == target)
}

/// Checks the goals of a tween and puts them in the order of their names, which is the
/// order they are set in.
fn check_goals(
    shared: &Shared,
    target: InstanceId,
    mut goals: Vec<(String, Value)>,
) -> mlua::Result<Vec<(String, Value)>> {
    goals.sort_by(|(a, _), (b, _)| a.cmp(b));
    let model = shared.model.borrow();
    let object = model.name(target).map(|name| name.to_string());
    let object = object.unwrap_or_default();
    for (name, goal) in &goals {
        let Some(expected) = crate::instance::scriptable(&model, target, name) else {
            return fail(format!(
                "TweenService:Create no property named '{name}' for object '{object}'"
            ));
        };
        let class = model.class_name(target).unwrap_or_default();
        let info = model.class_db().property(&class, name);
        if info.is_some_and(|info| info.tags.read_only) {
            return fail(format!(
                "TweenService:Create property named '{name}' on object '{object}' is read only"
            ));
        }
        let now = model.get(target, name).unwrap_or(Value::Nil);
        if !can_tween(&now) {
            return fail(format!(
                "TweenService:Create property named '{name}' on object '{object}' is not a \
                 data type that can be tweened"
            ));
        }
        if interpolate(&now, goal, 0.0).is_none() {
            return fail(format!(
                "TweenService:Create property named '{name}' cannot be tweened due to type \
                 mismatch (property is a '{}', but given type is '{}')",
                expected.type_name(),
                goal.type_name()
            ));
        }
    }
    Ok(goals)
}

/// Writes the state scripts see.
fn show(shared: &Shared, instance: Option<InstanceId>, playback: Playback) {
    if let Some(instance) = instance {
        let mut model = shared.model.borrow_mut();
        let _ = model.set_unchecked(instance, "PlaybackState", playback.item());
    }
}

/// Plays a tween from its beginning, or on from where it was paused. One that is
/// already on its way plays on.
fn play(shared: &Shared, id: u64) {
    let now = shared.scheduler.borrow().time();
    let state = &shared.tweens;
    let (resumed, waits, instance) = {
        let mut tweens = state.tweens.borrow_mut();
        let Some(tween) = tweens.get_mut(&id) else {
            return;
        };
        if tween.playback.is_active() {
            return;
        }
        let resumed = tween.playback == Playback::Paused;
        tween.since = if resumed { now - tween.since } else { now };
        let waits = !resumed && tween.info.wait() > 0.0;
        tween.playback = if waits {
            Playback::Delayed
        } else {
            Playback::Playing
        };
        (resumed, waits, tween.instance)
    };
    state.active.borrow_mut().push(id);
    if waits {
        show(shared, instance, Playback::Delayed);
    } else {
        begin(shared, id, !resumed);
    }
}

/// A tween starts to move: it takes over its properties from any older tween, and,
/// unless it only goes on, notes where they are.
fn begin(shared: &Shared, id: u64, from_here: bool) {
    let state = &shared.tweens;
    let older: Vec<u64> = {
        let tweens = state.tweens.borrow();
        let Some(tween) = tweens.get(&id) else {
            return;
        };
        let shares = |other: &Tween| {
            other.target == tween.target
                && other.playback == Playback::Playing
                && other
                    .goals
                    .iter()
                    .any(|(name, _)| tween.goals.iter().any(|(mine, _)| mine == name))
        };
        let active = state.active.borrow();
        active
            .iter()
            .copied()
            .filter(|other| *other != id && tweens.get(other).is_some_and(shares))
            .collect()
    };
    for other in older {
        finish(shared, other, Playback::Cancelled);
    }
    let instance = {
        let mut tweens = state.tweens.borrow_mut();
        let Some(tween) = tweens.get_mut(&id) else {
            return;
        };
        tween.playback = Playback::Playing;
        if from_here {
            let model = shared.model.borrow();
            let read = |(name, _): &(String, Value)| model.get(tween.target, name);
            tween.starts = tween
                .goals
                .iter()
                .map(|goal| read(goal).unwrap_or(Value::Nil))
                .collect();
        }
        tween.instance
    };
    show(shared, instance, Playback::Playing);
}

/// A tween stops for good, until it is played again: `Completed` fires and what waits
/// for its end is told.
fn finish(shared: &Shared, id: u64, playback: Playback) {
    let state = &shared.tweens;
    state.active.borrow_mut().retain(|active| *active != id);
    let (instance, done) = {
        let mut tweens = state.tweens.borrow_mut();
        let Some(tween) = tweens.get_mut(&id) else {
            return;
        };
        tween.playback = playback;
        tween.starts.clear();
        (tween.instance, tween.done.take())
    };
    show(shared, instance, playback);
    match instance {
        Some(instance) => {
            let mut model = shared.model.borrow_mut();
            let _ = model.fire(instance, &Signal::named("Completed"), &[playback.item()]);
        }
        // Nobody can play it again.
        None => state.remove(id),
    }
    if let Some(done) = done {
        let completed = playback == Playback::Completed;
        let task = Task::Host(Box::new(move |shared| done(shared, completed)));
        shared.schedule(task, |scheduler, task| scheduler.defer(task));
    }
}

fn pause(shared: &Shared, id: u64) {
    let now = shared.scheduler.borrow().time();
    let state = &shared.tweens;
    let instance = {
        let mut tweens = state.tweens.borrow_mut();
        let Some(tween) = tweens.get_mut(&id) else {
            return;
        };
        if tween.playback != Playback::Playing {
            return;
        }
        tween.playback = Playback::Paused;
        tween.since = now - tween.since;
        tween.instance
    };
    state.active.borrow_mut().retain(|active| *active != id);
    show(shared, instance, Playback::Paused);
}

fn cancel(shared: &Shared, id: u64) {
    let playback = shared.tweens.playback(id);
    if playback.is_some_and(|playback| playback.is_active() || playback == Playback::Paused) {
        finish(shared, id, Playback::Cancelled);
    }
}

// ----- The step -----

/// Moves every tween to the scheduler's time. Called once a step.
pub(crate) fn advance(shared: &Shared) {
    if !shared.tweens.is_active() {
        return;
    }
    let active = shared.tweens.active.borrow().clone();
    for id in active {
        advance_one(shared, id);
    }
    flush_if_immediate(shared);
}

fn advance_one(shared: &Shared, id: u64) {
    let state = &shared.tweens;
    let (target, instance, starts_at) = {
        let tweens = state.tweens.borrow();
        // One that an earlier tween of this step has cancelled does not move.
        let Some(tween) = tweens.get(&id).filter(|tween| tween.playback.is_active()) else {
            return;
        };
        (
            tween.target,
            tween.instance,
            tween.since + tween.info.wait(),
        )
    };
    {
        let model = shared.model.borrow();
        if instance.is_some_and(|instance| model.is_destroyed(instance) != Ok(false)) {
            drop(model);
            state.remove(id);
            return;
        }
        if model.is_destroyed(target) != Ok(false) {
            drop(model);
            finish(shared, id, Playback::Cancelled);
            return;
        }
    }
    if state.playback(id) == Some(Playback::Delayed) {
        if !shared.scheduler.borrow().has_reached(starts_at) {
            return;
        }
        begin(shared, id, true);
    }
    let (values, ended) = {
        let tweens = state.tweens.borrow();
        let Some(tween) = tweens.get(&id) else {
            return;
        };
        let scheduler = shared.scheduler.borrow();
        // By the rule that ends a wait, so that the two end in one step.
        let ended = scheduler.has_reached(starts_at + tween.info.length());
        let alpha = if ended {
            tween.info.last_alpha()
        } else {
            tween.info.alpha(scheduler.time() - starts_at)
        };
        let values: Vec<(String, Value)> = tween
            .goals
            .iter()
            .zip(&tween.starts)
            .filter_map(|((name, goal), start)| {
                let value = if ended && alpha == 1.0 {
                    goal.clone()
                } else if ended {
                    start.clone()
                } else {
                    interpolate(start, goal, alpha)?
                };
                Some((name.clone(), value))
            })
            .collect();
        (values, ended)
    };
    for (name, value) in values {
        // A property that takes no value now, for whatever reason, keeps the one it has.
        let _ = signal::set(shared, target, &name, value);
    }
    if ended {
        finish(shared, id, Playback::Completed);
    }
}

/// Forgets the tweens nobody can play again: their `Tween` is destroyed, or no script
/// holds it and it does not move. A `Tween` nothing has to do with is destroyed, so that it
/// no longer names what it moved. Making one does this each time there are twice as many.
pub(crate) fn sweep(shared: &Shared) {
    let state = &shared.tweens;
    let gone: Vec<u64> = {
        let model = shared.model.borrow();
        let tweens = state.tweens.borrow();
        let is_gone = |tween: &Tween| {
            let Some(instance) = tween.instance else {
                return false;
            };
            if tween.playback.is_active() {
                return false;
            }
            if model.is_descendant_of(tween.target, model.root()) != Ok(true) {
                let held = shared.is_held(instance);
                shared.collecting.note(instance, held);
            }
            model.is_destroyed(instance) != Ok(false)
                || (!shared.is_held(instance) && model.parent(instance) == Ok(None))
        };
        tweens
            .iter()
            .filter(|(_, tween)| is_gone(tween))
            .map(|(id, _)| *id)
            .collect()
    };
    for id in gone {
        let instance = state.tweens.borrow().get(&id).and_then(|t| t.instance);
        state.remove(id);
        let mut model = shared.model.borrow_mut();
        let over = instance.filter(|instance| {
            model.parent(*instance) == Ok(None) && !shared.is_used(&model, *instance)
        });
        if let Some(instance) = over {
            // Fails only for one that is gone already.
            let _ = model.destroy(instance);
        }
    }
    state.sweep_at.set(state.tweens.borrow().len() * 2);
}

// ----- Methods -----

fn create(shared: &Shared, args: &Args) -> mlua::Result<InstanceId> {
    let Some(target) = args.optional_instance(1)? else {
        return args.bad(1, "Instance");
    };
    let Ok(Value::TweenInfo(info)) = from_lua(args.get(2)) else {
        return args.bad(2, "TweenInfo");
    };
    let LuaValue::Table(table) = args.get(3) else {
        return args.bad(3, "Dictionary");
    };
    let mut goals = Vec::new();
    for pair in table.pairs::<LuaValue, LuaValue>() {
        let (name, goal) = pair?;
        let LuaValue::String(name) = name else {
            return args.bad(3, "Dictionary");
        };
        let name = name.to_string_lossy();
        match from_lua(&goal) {
            Ok(goal) => goals.push((name, goal)),
            Err(type_name) => {
                return fail(format!(
                    "TweenService:Create property named '{name}' cannot be tweened to a \
                     value of type '{type_name}'"
                ))
            }
        }
    }
    let goals = check_goals(shared, target, goals)?;
    let state = &shared.tweens;
    let count = state.tweens.borrow().len();
    if count >= state.sweep_at.get().max(FIRST_SWEEP) {
        sweep(shared);
    }
    let instance = {
        let mut model = shared.model.borrow_mut();
        let made = model.create_unchecked("Tween").and_then(|id| {
            model.set_unchecked(id, "Instance", Value::Instance(Some(target)))?;
            model.set_unchecked(id, "TweenInfo", Value::TweenInfo(info))?;
            Ok(id)
        });
        or_fail(made)?
    };
    shared.tweens.add(Tween {
        instance: Some(instance),
        target,
        info,
        goals,
        starts: Vec::new(),
        playback: Playback::Begin,
        since: 0.0,
        done: None,
    });
    Ok(instance)
}

/// The three older methods: goals first, then the direction, style, time, whether to
/// take over from a tween on its way, and what to call at the end.
fn tween_gui(shared: &Rc<Shared>, args: &Args, properties: &[&str]) -> mlua::Result<bool> {
    let target = args.this()?;
    let mut goals = Vec::new();
    for (index, property) in properties.iter().enumerate() {
        match from_lua(args.get(index + 1)) {
            Ok(goal @ Value::UDim2(_)) => goals.push(((*property).to_owned(), goal)),
            _ => return args.bad(index + 1, "UDim2"),
        }
    }
    let at = properties.len() + 1;
    let info = TweenInfo {
        direction: direction_arg(shared, args, at)?,
        style: style_arg(shared, args, at + 1)?,
        time: args.number_or(at + 2, 1.0)?,
        ..TweenInfo::default()
    };
    let takes_over = !matches!(args.get(at + 3), LuaValue::Nil | LuaValue::Boolean(false));
    let done = if args.get(at + 4).is_nil() {
        None
    } else {
        let callback = args.function(at + 4)?;
        let done: Done = Box::new(move |shared, completed| {
            let status = Value::enum_item("TweenStatus", u32::from(completed));
            if let Some(lua) = shared.lua.try_upgrade() {
                shared.call_in_thread(&lua, &callback, &[status]);
            }
        });
        Some(done)
    };
    if !takes_over && is_tweening(shared, target) {
        return Ok(false);
    }
    start(shared, target, info, goals, done)?;
    Ok(true)
}

/// `SmoothDamp`: a step from a value to its target, and the velocity to give the next.
fn damp(shared: &Shared, args: &Args) -> mlua::Result<[Value; 2]> {
    if args.get(4).is_nil() {
        return missing(4);
    }
    let how = Damping {
        smooth_time: args.cast_number(4)?,
        max_speed: match args.get(5) {
            LuaValue::Nil => f64::INFINITY,
            _ => args.cast_number(5)?,
        },
        dt: match args.get(6) {
            LuaValue::Nil => shared.tweens.length.get(),
            _ => args.cast_number(6)?,
        },
    };
    let given = |index| from_lua(args.get(index)).unwrap_or(Value::Nil);
    let of = |index: usize, to: &str| cannot_cast(args.get(index), to);
    Ok(match given(1) {
        Value::Number(_) => {
            let number = |index| args.cast_number(index).map(|n| [n as f32]);
            let ([value], [speed]) = smooth_damp(number(1)?, number(2)?, number(3)?, how);
            [value, speed].map(|n| Value::Number(f64::from(n)))
        }
        Value::Vector2(from) => {
            let vector = |index| match given(index) {
                Value::Vector2(vector) => Ok(vector),
                _ => of(index, "Vector2"),
            };
            let (value, speed) = smooth_damp(from, vector(2)?, vector(3)?, how);
            [value, speed].map(Value::Vector2)
        }
        Value::Vector3(from) => {
            let (to, speed) = (args.cast_vector3(2)?, args.cast_vector3(3)?);
            let (value, speed) = smooth_damp(from, to, speed, how);
            [value, speed].map(Value::Vector3)
        }
        Value::CFrame(from) => {
            let (to, speed) = (args.cast_cframe(2)?, args.cast_cframe(3)?);
            let (value, speed) = smooth_damp_frame(&from, &to, &speed, how);
            [value, speed].map(Value::CFrame)
        }
        _ => {
            return fail(format!(
                "Unsupported type ({}) for argument #1 in TweenService.SmoothDamp. SmoothDamp supports number, Vector2, Vector3, and CFrame.",
                script_type_name(args.get(1))
            ))
        }
    })
}

/// Adds the methods to the method table the glue wraps. It comes after the sound's,
/// whose `Play` and `Pause` it shares.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;

    let s = shared.clone();
    methods.raw_set(
        "Create",
        guard(lua, "Create", move |lua, args| {
            args.this()?;
            let tween = create(&s, &args)?;
            s.instance(lua, tween)
        })?,
    )?;
    let s = shared.clone();
    methods.raw_set(
        "GetValue",
        guard(lua, "GetValue", move |_, args| {
            args.this()?;
            let alpha = args.number(1)?;
            let (style, direction) = (style_arg(&s, &args, 2)?, direction_arg(&s, &args, 3)?);
            Ok(ease(style, direction, alpha))
        })?,
    )?;
    let s = shared.clone();
    methods.raw_set(
        "SmoothDamp",
        guard(lua, "SmoothDamp", move |lua, args| {
            args.this()?;
            let [value, speed] = damp(&s, &args)?;
            Ok((s.to_lua(lua, &value)?, s.to_lua(lua, &speed)?))
        })?,
    )?;

    type Control = fn(&Shared, u64);
    let controls: [(&'static str, Control); 3] =
        [("Play", play), ("Pause", pause), ("Cancel", cancel)];
    for (name, control) in controls {
        let s = shared.clone();
        let mine = guard(lua, name, move |_, args| {
            let instance = args.this()?;
            let id = s.tweens.by_instance.borrow().get(&instance).copied();
            if let Some(id) = id {
                control(&s, id);
                flush_if_immediate(&s);
            }
            Ok(())
        })?;
        share_method(lua, shared, &methods, name, vec![TWEEN], mine)?;
    }

    let older: [(&'static str, &[&str]); 3] = [
        ("TweenPosition", &["Position"]),
        ("TweenSize", &["Size"]),
        ("TweenSizeAndPosition", &["Size", "Position"]),
    ];
    for (name, properties) in older {
        let s = shared.clone();
        let function = guard(lua, name, move |_, args| {
            let plays = tween_gui(&s, &args, properties)?;
            flush_if_immediate(&s);
            Ok(plays)
        })?;
        methods.raw_set(name, function)?;
    }
    Ok(())
}
