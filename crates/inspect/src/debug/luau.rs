//! Luau's own debug interface: lines that break, a thread gone through one instruction at a
//! time, and what its functions hold.
//!
//! It is foreign functions, which `mlua` declares and wraps none of. Calling one is `unsafe`,
//! which the workspace denies; in this crate it is allowed in this module alone. What is
//! outside of it gets values of `mlua`'s, and no address that it could read by.
#![allow(unsafe_code)]

use std::cell::RefCell;
use std::ffi::{c_char, c_int, CStr};
use std::rc::{Rc, Weak};

use mlua::{ffi, Function, Lua, MultiValue, Table, Thread, Value};
use placewright_script::debugged;

use super::side::Side;

/// The most functions of a thread, and names of one of them, that are told of.
const MOST_FRAMES: c_int = 60;
const MOST_NAMES: c_int = 250;

/// What Luau calls the hook for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A line that is set to break is about to run.
    Break,
    /// An instruction of a thread that is gone through one at a time is.
    Step,
}

/// Where a thread is: its address, how many functions are on its stack, and the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct At {
    pub thread: usize,
    pub depth: i32,
    pub line: i32,
}

/// What a thread does after the hook.
pub enum Then {
    Goes,
    /// It waits there, with all that wait for it.
    Stops,
    /// It fails.
    Fails,
}

/// A function of a stopped thread.
pub struct Frame {
    /// The name of its chunk, and its own.
    pub chunk: String,
    pub name: String,
    pub line: i32,
    pub function: Function,
    /// From the outermost block on: of two of a name the later one is meant.
    pub locals: Vec<(String, Value)>,
    pub upvalues: Vec<(String, Value)>,
}

/// A thread in the hook, which stays there while this is looked at.
pub struct Here {
    state: *mut ffi::lua_State,
}

/// A thread that is stopped, and those that wait for it. The runtime keeps them all until it
/// goes on, and this is gone by then.
pub struct Halted(Vec<*mut ffi::lua_State>);

thread_local! {
    /// The sides whose states run on this thread, by the addresses of their main threads.
    static SIDES: RefCell<Vec<(usize, Weak<Side>)>> = const { RefCell::new(Vec::new()) };
}

/// Has a state tell `side` of each line that breaks.
pub fn install(lua: &Lua, side: &Rc<Side>) -> mlua::Result<()> {
    let mut main = 0;
    // SAFETY: the callbacks are the state's own, and this is its thread. `mlua` uses none of
    // these two.
    unsafe {
        lua.exec_raw::<()>((), |state| {
            main = ffi::lua_mainthread(state) as usize;
            let callbacks = ffi::lua_callbacks(state);
            (*callbacks).debugbreak = Some(breaks);
            (*callbacks).debugstep = Some(steps);
        })?;
    }
    SIDES.with_borrow_mut(|sides| {
        sides.retain(|(at, side)| *at != main && side.strong_count() > 0);
        sides.push((main, Rc::downgrade(side)));
    });
    Ok(())
}

unsafe extern "C-unwind" fn breaks(state: *mut ffi::lua_State, at: *mut ffi::lua_Debug) {
    // SAFETY: Luau calls it with the thread that runs, and where that is.
    unsafe { hook(state, at, Kind::Break) }
}

unsafe extern "C-unwind" fn steps(state: *mut ffi::lua_State, at: *mut ffi::lua_Debug) {
    // SAFETY: as above.
    unsafe { hook(state, at, Kind::Step) }
}

unsafe fn hook(state: *mut ffi::lua_State, at: *mut ffi::lua_Debug, kind: Kind) {
    // SAFETY: the state is the thread that runs, as the caller says, and only it is asked.
    let (main, at) = unsafe {
        let at = At {
            thread: state as usize,
            depth: ffi::lua_stackdepth(state),
            line: (*at).currentline,
        };
        (ffi::lua_mainthread(state) as usize, at)
    };
    let side = SIDES.with_borrow(|sides| {
        let side = sides.iter().find(|(its, _)| *its == main);
        side.and_then(|(_, side)| side.upgrade())
    });
    let Some(side) = side else {
        return;
    };
    let then = side.happens(&Here { state }, at, kind);
    drop(side);
    match then {
        Then::Goes => {}
        // SAFETY: it was asked whether it may yield here. Luau leaves the thread as it comes
        // back from the hook, and goes on at the same instruction when it is resumed with
        // nothing. Nothing of Rust's is left to be dropped.
        Then::Stops => unsafe {
            ffi::lua_yield(state, 0);
        },
        // SAFETY: an error may be raised in the hook, and nothing is left to be dropped.
        Then::Fails => unsafe {
            ffi::luaL_error(state, c"it takes too long".as_ptr());
        },
    }
}

/// Text of Luau's.
///
/// # Safety
///
/// It is null, or ends in a zero and lives for the length of the call.
unsafe fn text(from: *const c_char) -> String {
    if from.is_null() {
        return String::new();
    }
    // SAFETY: as the caller says.
    unsafe { CStr::from_ptr(from) }
        .to_string_lossy()
        .into_owned()
}

impl Here {
    /// Has the thread stopped as the hook ends, if nobody is in the middle of a call for it.
    pub fn stops(&self) -> Option<Halted> {
        // SAFETY: the thread is in the hook.
        let may = unsafe { ffi::lua_isyieldable(self.state) } != 0;
        (may && debugged::stops(self.state as usize)).then(|| Halted(vec![self.state]))
    }

    /// Goes through the thread one instruction at a time no more.
    pub fn runs(&self) {
        // SAFETY: as above.
        unsafe { ffi::lua_singlestep(self.state, 0) }
    }

    /// The name of the chunk that the thread is in.
    pub fn chunk(&self) -> String {
        // SAFETY: as above, and the innermost function is there.
        unsafe { info(self.state, 0).0 }
    }

    /// The functions on its stack, from the innermost, with what they hold. Those that are
    /// not Luau's are left out.
    pub fn frames(&self, lua: &Lua) -> mlua::Result<Vec<Frame>> {
        let state = self.state;
        let mut frames = Vec::new();
        // SAFETY: the thread is in the hook, in which Luau lets it be read. What is pushed on
        // its stack is popped by the end, and each level asked for is there.
        unsafe {
            for level in 0..ffi::lua_stackdepth(state).min(MOST_FRAMES) {
                let (chunk, name, line) = info(state, level);
                if line < 0 {
                    continue;
                }
                if ffi::lua_checkstack(state, 8) == 0 {
                    break;
                }
                // One table with the function and all the values, in the order of the names.
                ffi::lua_createtable(state, 8, 0);
                let all = ffi::lua_gettop(state);
                let mut names = [Vec::new(), Vec::new()];
                let mut count = 1;
                let mut ar: ffi::lua_Debug = std::mem::zeroed();
                ffi::lua_getinfo(state, level, c"f".as_ptr(), &raw mut ar);
                ffi::lua_pushvalue(state, -1);
                ffi::lua_rawseti(state, all, 1);
                for n in 1..=MOST_NAMES {
                    let name = ffi::lua_getupvalue(state, -1, n);
                    if name.is_null() {
                        break;
                    }
                    count += 1;
                    names[1].push((text(name), count));
                    ffi::lua_rawseti(state, all, count);
                }
                ffi::lua_settop(state, all);
                for n in 1..=MOST_NAMES {
                    let name = ffi::lua_getlocal(state, level, n);
                    if name.is_null() {
                        break;
                    }
                    count += 1;
                    names[0].push((text(name), count));
                    ffi::lua_rawseti(state, all, count);
                }
                let kept = ffi::lua_ref(state, -1);
                ffi::lua_settop(state, all - 1);
                let all: Table = lua.exec_raw((), |state| {
                    ffi::lua_rawgeti(state, ffi::LUA_REGISTRYINDEX, kept.into());
                })?;
                ffi::lua_unref(state, kept);
                let values = |names: Vec<(String, _)>| {
                    let named = names.into_iter().filter(|(name, _)| !name.starts_with('('));
                    named
                        .map(|(name, at)| Ok((name, all.raw_get(at)?)))
                        .collect::<mlua::Result<Vec<_>>>()
                };
                let [locals, upvalues] = names;
                frames.push(Frame {
                    chunk,
                    name,
                    line,
                    function: all.raw_get(1)?,
                    locals: values(locals)?,
                    upvalues: values(upvalues)?,
                });
            }
        }
        Ok(frames)
    }
}

/// The chunk, the name and the line of the function at a level. The line is below 0 for one
/// that is not Luau's.
///
/// # Safety
///
/// The state is a thread that runs or waits, and has that level.
unsafe fn info(state: *mut ffi::lua_State, level: c_int) -> (String, String, i32) {
    // SAFETY: what is zero is a whole `lua_Debug`, and Luau's texts last while the function is
    // on the stack.
    unsafe {
        let mut ar: ffi::lua_Debug = std::mem::zeroed();
        if ffi::lua_getinfo(state, level, c"sln".as_ptr(), &raw mut ar) == 0 {
            return (String::new(), String::new(), -1);
        }
        let source = text(ar.source);
        let chunk = source.strip_prefix('=').unwrap_or(&source).to_owned();
        (chunk, text(ar.name), ar.currentline)
    }
}

impl Halted {
    /// Has the thread, and those that resume it, gone through one instruction at a time from
    /// when they go on.
    pub fn step(&mut self) {
        let waiters = debugged::waiters().into_iter();
        self.0.extend(waiters.map(|it| it as *mut ffi::lua_State));
        for state in &self.0 {
            // SAFETY: they wait, and the runtime keeps them until they have gone on. Only
            // the thread that was stopped last has waiters that are told of, and this is it,
            // as nothing of its runtime has run since.
            unsafe { ffi::lua_singlestep(*state, 1) }
        }
    }
}

/// Has a line of a chunk break, or not. Gives the line that does: the next that has code, or
/// none after the last.
pub fn set(lua: &Lua, function: &Function, line: i32, breaks: bool) -> Option<i32> {
    let mut at = -1;
    // SAFETY: the function is the one argument, and one of Luau's own, as only those are kept.
    let done: mlua::Result<()> = unsafe {
        lua.exec_raw(function, |state| {
            at = ffi::lua_breakpoint(state, -1, line, c_int::from(breaks));
            ffi::lua_pop(state, 1);
        })
    };
    (done.is_ok() && at > 0).then_some(at)
}

/// Calls a function in a thread of its own that is gone through one instruction at a time.
/// Gives nothing if it waits for something.
pub fn call(lua: &Lua, function: Function) -> mlua::Result<Option<MultiValue>> {
    let thread: Thread = lua.create_thread(function)?;
    // SAFETY: the address of a thread is that of its state, and it lives while `thread` does.
    unsafe { ffi::lua_singlestep(thread.to_pointer() as *mut ffi::lua_State, 1) };
    let given = thread.resume::<MultiValue>(())?;
    let waits = thread.status() == mlua::thread::ThreadStatus::Resumable;
    Ok((!waits).then_some(given))
}
