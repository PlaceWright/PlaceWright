//! One side of the game, a server's scripts or a player's: its chunks, the lines they stop
//! at, and the thread that is stopped. It lives on the thread its scripts run on.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

use mlua::{Function, Lua, Value, WeakLua};
use placewright_core::DataModel;
use placewright_native::clock::GameClock;
use placewright_script::debugged::Debugs;
use placewright_script::Runtime;
use serde_json::{json, Value as Json};

use super::luau::{self, At, Frame, Halted, Here, Kind, Then};
use super::values::{expression, Inside, Teller, Told};
use super::{Debugger, How, Said, Wanted};

/// How many instructions an expression may take, as the game stands still meanwhile.
const MOST_INSTRUCTIONS: u32 = 5_000_000;

/// How often a side that waits in the middle of a call looks whether the game goes on.
const LOOK: Duration = Duration::from_millis(10);

/// What a side does to the whole game.
pub struct Game {
    /// What the side runs by.
    pub clock: GameClock,
    /// Whether that follows the servers' in another process, and so stands still and goes on
    /// a moment after it was asked to.
    pub apart: bool,
    pub stop: Box<dyn Fn()>,
    pub go: Box<dyn Fn()>,
}

/// The code of a script, as it was loaded once.
struct Chunk {
    name: String,
    source: String,
    /// Its main function, with nothing of the script's own in it.
    function: Function,
    /// The lines that are set, each with which of the wanted ones it is.
    lines: HashMap<i32, usize>,
}

/// A step that goes on until the script is at another line.
#[derive(Clone, Copy)]
struct Step {
    how: How,
    from: At,
}

/// The game stopped by this side.
struct Stopped {
    at: Option<(At, Kind)>,
    frames: Vec<Frame>,
    /// None for a thread that waits in the middle of a call, and where none is stopped.
    halted: Option<Halted>,
    how: How,
    told: Told,
}

pub struct Side {
    number: u64,
    debugger: Debugger,
    from: Receiver<Said>,
    game: Game,
    lua: WeakLua,
    model: Rc<RefCell<DataModel>>,
    type_of: Option<Function>,
    chunks: RefCell<Vec<Chunk>>,
    wanted: RefCell<Arc<[Wanted]>>,
    /// The line each wanted one is at, as was told.
    told: RefCell<HashMap<u64, i32>>,
    /// The instructions left to what is run to look at the game, which stops at no line.
    looking: Cell<Option<u32>>,
    /// Where a thread goes on, whose line breaks once more as it does.
    passes: Cell<Option<At>>,
    step: Cell<Option<Step>>,
    /// The functions whose every line is set for a step.
    set: RefCell<Vec<(Function, Vec<i32>)>>,
    stopped: RefCell<Option<Stopped>>,
    /// Whether the game was asked to stand still by this side and its clock does not yet.
    asked: Cell<bool>,
    /// Whether the thread that waits in the middle of a call is to go on.
    released: Cell<bool>,
}

/// Gives the script crate a side without keeping it there.
struct Loads(Rc<Side>);

impl Debugs for Loads {
    fn loaded(&self, lua: &Lua, name: &str, source: &str, function: &Function) {
        self.0.loaded(lua, name, source, function);
    }

    fn made(&self, lua: &Lua) {
        self.0.set_all(lua);
    }
}

/// A chunk's name with what is the player's in it left open, as `Players.*.PlayerGui.Menu`.
fn is_named(pattern: &str, name: &str) -> bool {
    let Some((before, after)) = pattern.split_once('*') else {
        return pattern == name;
    };
    let between = name
        .strip_prefix(before)
        .and_then(|it| it.strip_suffix(after));
    between.is_some_and(|it| !it.is_empty() && !it.contains('.'))
}

impl Side {
    /// Of a runtime none of whose scripts has started.
    pub fn attach(debugger: &Debugger, runtime: &Runtime, name: &str, game: Game) -> Rc<Side> {
        let (number, from, wanted) = debugger.add(name);
        let mut made = None;
        runtime.debug_with(|lua| {
            let side = Rc::new(Side {
                number,
                debugger: debugger.clone(),
                from,
                game,
                lua: lua.weak(),
                model: Rc::clone(runtime.model()),
                type_of: lua.globals().get("typeof").ok(),
                chunks: RefCell::default(),
                wanted: RefCell::new(wanted),
                told: RefCell::default(),
                looking: Cell::new(None),
                passes: Cell::new(None),
                step: Cell::new(None),
                set: RefCell::default(),
                stopped: RefCell::default(),
                asked: Cell::new(false),
                released: Cell::new(false),
            });
            // Without it no line breaks, and the game is played all the same.
            let _ = luau::install(lua, &side);
            made = Some(Rc::clone(&side));
            Rc::new(Loads(side))
        });
        made.unwrap_or_else(|| unreachable!("the runtime makes it at once"))
    }

    /// Whether its clock is still to follow the game's, which it has had stopped.
    pub fn waits_for_clock(&self) -> bool {
        self.asked.get()
    }

    /// The side's clock stands still, as it asked.
    pub fn clock_stands(&self) {
        self.asked.set(false);
    }

    fn tell(&self, mut what: Json) {
        what["side"] = self.number.into();
        self.debugger.tell(&what);
    }

    // The lines.

    fn loaded(&self, lua: &Lua, name: &str, source: &str, function: &Function) {
        // One that shares the code and not the environment, which would keep the script.
        let own = function.deep_clone().and_then(|own| {
            own.set_environment(lua.create_table()?)?;
            Ok(own)
        });
        let Ok(function) = own else { return };
        let mut chunk = Chunk {
            name: name.to_owned(),
            source: source.to_owned(),
            function,
            lines: HashMap::new(),
        };
        self.set_lines(lua, &mut chunk);
        self.chunks.borrow_mut().push(chunk);
    }

    fn set_lines(&self, lua: &Lua, chunk: &mut Chunk) {
        for (at, wanted) in self.wanted.borrow().iter().enumerate() {
            let named = wanted.names.iter().any(|name| is_named(name, &chunk.name));
            // A copy made elsewhere in the tree has the file's text.
            if !named && wanted.text.as_deref() != Some(&chunk.source) {
                continue;
            }
            let line = luau::set(lua, &chunk.function, wanted.line, true);
            if let Some(line) = line {
                chunk.lines.entry(line).or_insert(at);
            }
            let line = line.unwrap_or(0);
            if self.told.borrow_mut().insert(wanted.id, line) != Some(line) {
                self.tell(json!({ "event": "line", "id": wanted.id, "line": line }));
            }
        }
    }

    /// Sets every line again, which a function that was given other code has lost.
    fn set_all(&self, lua: &Lua) {
        for chunk in &mut *self.chunks.borrow_mut() {
            if !chunk.lines.is_empty() {
                self.set_lines(lua, chunk);
            }
        }
        for (function, lines) in &*self.set.borrow() {
            for line in lines {
                luau::set(lua, function, *line, true);
            }
        }
    }

    fn take_wanted(&self, wanted: Arc<[Wanted]>) {
        let Some(lua) = self.lua.try_upgrade() else {
            return;
        };
        self.wanted.replace(wanted);
        self.passes.set(None);
        self.told.borrow_mut().clear();
        for chunk in &mut *self.chunks.borrow_mut() {
            for (line, _) in chunk.lines.drain() {
                luau::set(&lua, &chunk.function, line, false);
            }
            self.set_lines(&lua, chunk);
        }
    }

    /// Takes away the lines that a step set.
    fn end_step(&self, lua: &Lua) {
        self.step.set(None);
        let set = self.set.take();
        if set.is_empty() {
            return;
        }
        for (function, lines) in set {
            for line in lines {
                luau::set(lua, &function, line, false);
            }
        }
        // Some of them are wanted besides.
        for chunk in &*self.chunks.borrow() {
            for line in chunk.lines.keys() {
                luau::set(lua, &chunk.function, *line, true);
            }
        }
    }

    // In the hook.

    /// What a thread does that is at a line that breaks, or is gone through.
    pub fn happens(&self, here: &Here, at: At, kind: Kind) -> Then {
        if let Some(left) = self.looking.get() {
            self.looking.set(Some(left.saturating_sub(1)));
            return match left {
                0 => Then::Fails,
                _ => Then::Goes,
            };
        }
        // Those that resume the thread may come here before it.
        if self.passes.get() == Some(at) {
            self.passes.set(None);
            return Then::Goes;
        }
        let step = self.step.get();
        if step.is_none() && kind == Kind::Step {
            here.runs();
            return Then::Goes;
        }
        let stepped = step.is_some_and(|step| step.ends(at, kind));
        if kind == Kind::Step && !stepped {
            return Then::Goes;
        }
        let Some(lua) = self.lua.try_upgrade() else {
            return Then::Goes;
        };
        let name = here.chunk();
        let wanted: Option<Wanted> = {
            let chunks = self.chunks.borrow();
            let mut of_name = chunks.iter().filter(|chunk| chunk.name == name).peekable();
            // The engine's own code is gone through and never shown.
            if of_name.peek().is_none() {
                return Then::Goes;
            }
            let wanted = of_name.find_map(|chunk| chunk.lines.get(&at.line));
            let all = self.wanted.borrow();
            wanted.and_then(|wanted| all.get(*wanted).cloned())
        };
        let wanted = wanted.filter(|_| kind == Kind::Break);
        if !stepped && wanted.is_none() {
            return Then::Goes;
        }
        let Ok(mut frames) = here.frames(&lua) else {
            return Then::Goes;
        };
        let chunks = self.chunks.borrow();
        frames.retain(|frame| chunks.iter().any(|chunk| chunk.name == frame.chunk));
        drop(chunks);
        let condition = wanted.as_ref().and_then(|wanted| wanted.condition.as_ref());
        let mut problem = None;
        if let Some(condition) = condition.filter(|_| !stepped) {
            match self.evaluate(&lua, condition, frames.first()) {
                Ok(Value::Nil | Value::Boolean(false)) => return Then::Goes,
                Ok(_) => {}
                // One that cannot be told stops, and says why.
                Err(why) => problem = Some(why),
            }
        }
        self.end_step(&lua);
        here.runs();
        let why = match wanted {
            Some(_) => "breakpoint",
            None => "step",
        };
        self.stop(at, kind, why, frames, problem);
        if let Some(halted) = here.stops() {
            if let Some(stopped) = &mut *self.stopped.borrow_mut() {
                stopped.halted = Some(halted);
            }
            return Then::Stops;
        }
        self.wait_here(&lua);
        Then::Goes
    }

    fn stop(&self, at: At, kind: Kind, why: &str, frames: Vec<Frame>, problem: Option<String>) {
        let told: Vec<Json> = frames
            .iter()
            .map(|it| {
                let of = self.wanted_in(&it.chunk);
                json!({ "script": it.chunk, "name": it.name, "line": it.line, "of": of })
            })
            .collect();
        self.stopped.replace(Some(Stopped {
            at: Some((at, kind)),
            frames,
            halted: None,
            how: How::On,
            told: Told::default(),
        }));
        self.stand_still();
        self.tell(json!({ "event": "stopped", "why": why, "frames": told, "words": problem }));
    }

    /// One of the wanted that is set in a chunk, which tells the file of a copy.
    fn wanted_in(&self, name: &str) -> Option<u64> {
        let (chunks, wanted) = (self.chunks.borrow(), self.wanted.borrow());
        let mut chunks = chunks.iter().filter(|chunk| chunk.name == name);
        let at = chunks.find_map(|chunk| chunk.lines.values().next())?;
        wanted.get(*at).map(|it| it.id)
    }

    fn stand_still(&self) {
        self.asked.set(self.game.apart && !self.game.clock.stands());
        (self.game.stop)();
    }

    /// Waits in the hook until the game goes on: for a thread that somebody is in the middle
    /// of a call for, such as a sort that asks which of two is first.
    fn wait_here(&self, lua: &Lua) {
        self.released.set(false);
        // A window's own clock does not move while its thread waits here.
        while !self.released.get() && (self.game.apart || self.game.clock.stands()) {
            match self.from.recv_timeout(LOOK) {
                Ok(said) => self.take(said),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        self.release(lua);
    }

    // Between two turns.

    /// Does what was asked, and has what was stopped go on once the game does. The host calls
    /// it before each of its turns.
    pub fn turn(&self, runtime: &Runtime) {
        while let Ok(said) = self.from.try_recv() {
            self.take(said);
        }
        let goes = !self.game.clock.stands() && !self.asked.get();
        if !goes || self.stopped.borrow().is_none() {
            return;
        }
        if let Some(lua) = self.lua.try_upgrade() {
            self.release(&lua);
            runtime.begin_turn(f64::INFINITY);
        }
    }

    /// Readies what was stopped to go on.
    fn release(&self, lua: &Lua) {
        let Some(mut stopped) = self.stopped.take() else {
            return;
        };
        self.tell(json!({ "event": "going" }));
        let Some((at, kind)) = stopped.at else {
            return;
        };
        let mut goes_through = false;
        if stopped.how != How::On {
            self.step.set(Some(Step {
                how: stopped.how,
                from: at,
            }));
            let mut set = Vec::new();
            for frame in &stopped.frames {
                let mut lines = Vec::new();
                while let Some(line) = luau::set(
                    lua,
                    &frame.function,
                    lines.last().map_or(1, |it| it + 1),
                    true,
                ) {
                    lines.push(line);
                }
                set.push((frame.function.clone(), lines));
            }
            self.set.replace(set);
            if let (How::Into, Some(halted)) = (stopped.how, &mut stopped.halted) {
                halted.step();
                goes_through = true;
            }
        }
        // Luau begins again with the instruction it stopped at, and so with its hook.
        let again = goes_through || kind == Kind::Break && self.is_set(&stopped, at.line);
        self.passes
            .set((again && stopped.halted.is_some()).then_some(at));
    }

    /// Whether the line that a thread is at breaks.
    fn is_set(&self, stopped: &Stopped, line: i32) -> bool {
        let name = stopped.frames.first().map(|frame| &frame.chunk);
        let chunks = self.chunks.borrow();
        let mut chunks = chunks.iter().filter(|chunk| Some(&chunk.name) == name);
        self.step.get().is_some() || chunks.any(|chunk| chunk.lines.contains_key(&line))
    }

    fn take(&self, said: Said) {
        match said {
            Said::Wanted(wanted) => self.take_wanted(wanted),
            Said::Go(how) => {
                if let Some(stopped) = &mut *self.stopped.borrow_mut() {
                    stopped.how = how;
                }
                self.released.set(true);
                (self.game.go)();
            }
            Said::Pause => {
                if self.stopped.borrow().is_none() {
                    self.stopped.replace(Some(Stopped {
                        at: None,
                        frames: Vec::new(),
                        halted: None,
                        how: How::On,
                        told: Told::default(),
                    }));
                    self.stand_still();
                    self.tell(json!({ "event": "stopped", "why": "pause", "frames": [] }));
                }
            }
            Said::Ask(number, what) => {
                let mut answer = self.answer(&what);
                answer["event"] = "answer".into();
                answer["number"] = number.into();
                self.tell(answer);
            }
        }
    }

    // What the stopped script holds.

    fn answer(&self, what: &Json) -> Json {
        let Some(lua) = self.lua.try_upgrade() else {
            return json!({ "problem": "the game has ended" });
        };
        let number = |name: &str| what[name].as_u64().and_then(|it| usize::try_from(it).ok());
        if let Some(text) = what["expression"].as_str() {
            let frame = number("frame").unwrap_or(0);
            let value = {
                let stopped = self.stopped.borrow();
                let frame = stopped.as_ref().and_then(|it| it.frames.get(frame));
                self.evaluate(&lua, text, frame)
            };
            return match value {
                Ok(value) => {
                    self.telling(|told, teller| json!({ "value": told.value(&value, teller) }))
                }
                Err(why) => json!({ "problem": why }),
            };
        }
        if let Some(inside) = number("inside") {
            return self.telling(|told, teller| json!({ "values": told.inside(inside, teller) }));
        }
        let mut stopped = self.stopped.borrow_mut();
        let Some(stopped) = &mut *stopped else {
            return json!({ "problem": "the script runs" });
        };
        let Some(frame) = number("frame").and_then(|at| stopped.frames.get(at)) else {
            return json!({ "problem": "there is no such function" });
        };
        let locals = stopped.told.keep(Inside::Names(frame.locals.clone()));
        let upvalues = stopped.told.keep(Inside::Names(frame.upvalues.clone()));
        json!({ "locals": locals, "upvalues": upvalues })
    }

    fn telling(&self, tell: impl FnOnce(&mut Told, &Teller) -> Json) -> Json {
        let Ok(model) = self.model.try_borrow() else {
            return json!({ "problem": "the tree is being changed" });
        };
        let teller = Teller {
            model: &model,
            type_of: self.type_of.as_ref(),
        };
        let mut stopped = self.stopped.borrow_mut();
        let mut none = Told::default();
        let told = stopped.as_mut().map_or(&mut none, |it| &mut it.told);
        self.looks(|| tell(told, &teller))
    }

    /// Does something for which scripts stop at no line, and may not take for ever.
    fn looks<R>(&self, what: impl FnOnce() -> R) -> R {
        let before = self.looking.replace(Some(MOST_INSTRUCTIONS));
        let done = what();
        self.looking.set(before);
        done
    }

    /// What an expression is in a function, or why that cannot be told.
    fn evaluate(&self, lua: &Lua, text: &str, frame: Option<&Frame>) -> Result<Value, String> {
        let names = frame.map_or_else(Vec::new, |frame| {
            let names = frame.upvalues.iter().chain(&frame.locals);
            names.cloned().collect()
        });
        let env = match frame {
            Some(frame) => frame.function.environment(),
            None => Some(lua.globals()),
        };
        let done = self.looks(|| {
            let function = expression(lua, text, names, env)?;
            luau::call(lua, function)
        });
        match done {
            Ok(Some(values)) => Ok(values.into_iter().next().unwrap_or(Value::Nil)),
            Ok(None) => Err("it waits for something, and the game stands still".to_owned()),
            Err(why) => {
                let why = why.to_string();
                let first = why.lines().next().unwrap_or_default();
                let first = first.trim_start_matches("runtime error: ");
                let first = first.trim_start_matches("syntax error: ");
                let said = first.strip_prefix("expression:1: ").unwrap_or(first);
                Err(said.to_owned())
            }
        }
    }
}

impl Drop for Side {
    fn drop(&mut self) {
        self.debugger.remove(self.number);
    }
}

impl Step {
    /// Whether it ends where a thread is now.
    fn ends(&self, at: At, kind: Kind) -> bool {
        let from = self.from;
        let same = at.thread == from.thread;
        // Other threads run the lines that were set too. Those that are gone through are this
        // one and those it resumes.
        if kind == Kind::Break && !same {
            return false;
        }
        match self.how {
            How::On => false,
            How::Over => same && at.depth <= from.depth,
            How::Out => same && at.depth < from.depth,
            How::Into => {
                !same || at.depth != from.depth || at.line != from.line || kind == Kind::Break
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_in_a_player_is_known_by_the_name_it_was_copied_from() {
        let gui = "Players.*.PlayerGui.Menu";
        assert!(is_named(gui, "Players.Ada.PlayerGui.Menu"));
        assert!(!is_named(gui, "Players.Ada.PlayerGui.Menu.Menu"));
        assert!(!is_named(gui, "Players.Ada.Other.PlayerGui.Menu"));
        assert!(!is_named(gui, "Players..PlayerGui.Menu"));
        assert!(is_named(
            "ServerScriptService.Main",
            "ServerScriptService.Main"
        ));
        assert!(!is_named(
            "ServerScriptService.Main",
            "ServerScriptService.Mai"
        ));
    }
}
