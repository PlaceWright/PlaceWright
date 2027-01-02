//! Making scripts into the processor's own code, away from the thread that runs them.
//!
//! Making all of a game's code so takes seconds. So a chunk begins in Luau's interpreter,
//! and its bytecode is handed to a thread of the host's, where a Luau state that runs
//! nothing makes the code of every function in it. The code is kept in one store for the
//! whole program, under a name that is a hash of the bytecode. Before a later step the
//! functions of the chunk are given it: calls after that run it, and a call that is under
//! way goes on as it was. A chunk whose code is in the store already, because the other
//! side of the game or an earlier place had the same, is given it before it first runs. A
//! host that lends no threads, and a browser, which has no way to make code, have all
//! interpreted.
//!
//! What this takes of Luau's code generator is not bound by `mlua`: `native/codegen.cpp`
//! reaches it. Calling it is `unsafe`, which the workspace denies; it is allowed in this
//! module and in [`direct`](crate::direct).
#![cfg_attr(not(target_arch = "wasm32"), allow(unsafe_code))]

#[cfg(target_arch = "wasm32")]
pub(super) use interpreted::Native;
#[cfg(not(target_arch = "wasm32"))]
pub(super) use made::Native;

/// Work for a thread of the host's.
pub type Job = Box<dyn FnOnce() + Send>;

/// What runs a job on another thread, as the host lends it.
type Runner = Box<dyn Fn(Job)>;

impl super::Runtime {
    /// Has scripts made into the processor's own code by jobs handed to `runner`, which runs
    /// each on a thread of its own. What was loaded before is made too. Without this, all is
    /// interpreted.
    pub fn make_code_with(&self, runner: impl Fn(Job) + 'static) {
        self.shared.native.lend(&self.lua, Box::new(runner));
    }

    /// How many functions of scripts have been given the processor's own code.
    pub fn functions_made(&self) -> usize {
        self.shared.native.given()
    }
}

#[cfg(target_arch = "wasm32")]
mod interpreted {
    use std::rc::Rc;

    use mlua::{Function, Lua};

    #[derive(Default)]
    pub(in crate::runtime) struct Native;

    impl Native {
        pub(in crate::runtime) fn join(_: &Lua) {}

        pub(super) fn lend(&self, _: &Lua, _: super::Runner) {}

        pub(in crate::runtime) fn loaded(&self, _: &Lua, _: &Function, _: &Rc<[u8]>) {}

        pub(in crate::runtime) fn take(&self, _: &Lua) {}

        pub(in crate::runtime) fn given(&self) -> usize {
            0
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod made {
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::ffi::{c_char, c_void};
    use std::ptr::NonNull;
    use std::rc::Rc;
    use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

    use mlua::{ffi, Function, Lua};
    use rustc_hash::FxHashMap;

    use super::Runner;

    extern "C" {
        fn placewright_codegen_store() -> *mut c_void;
        fn placewright_codegen_join(state: *mut ffi::lua_State, store: *mut c_void);
        fn placewright_codegen_maker(store: *mut c_void) -> *mut ffi::lua_State;
        fn placewright_codegen_make(
            state: *mut ffi::lua_State,
            name: *const u8,
            bytecode: *const c_char,
            size: usize,
        ) -> bool;
        fn placewright_codegen_take(state: *mut ffi::lua_State, name: *const u8) -> u32;
    }

    /// How many threads make code at once.
    const HANDS: usize = 3;

    /// How many chunks wait for each thread at work before another begins.
    const A_LOT: usize = 8;

    /// How much bytecode code is made of, in bytes: what is loaded past it is interpreted. A
    /// large game has half of this, and one that goes on loading new text keeps no more.
    const MOST_BYTECODE: usize = 64 << 20;

    /// What a chunk's code is kept under: a hash of its bytecode.
    type Name = [u8; 16];

    fn name_of(bytecode: &[u8]) -> Name {
        let mut name = Name::default();
        name.copy_from_slice(&blake3::hash(bytecode).as_bytes()[..16]);
        name
    }

    /// The code generator's store of code. It takes calls from any thread, and is never
    /// taken away.
    struct Store(NonNull<c_void>);

    // SAFETY: the store guards itself with locks of its own, as it is made to be used by
    // many states on many threads.
    unsafe impl Send for Store {}
    // SAFETY: as above.
    unsafe impl Sync for Store {}

    /// A Luau state that only makes code. It keeps every chunk it made code for, and so
    /// the store keeps the code.
    struct Maker(NonNull<ffi::lua_State>);

    // SAFETY: a state may be used by any thread, by one at a time, and whoever has the
    // `Maker` is the only one with the state.
    unsafe impl Send for Maker {}

    enum Progress {
        Waiting,
        Made,
        /// Luau makes no code of it.
        None,
    }

    #[derive(Default)]
    struct Work {
        known: FxHashMap<Name, Progress>,
        waiting: VecDeque<(Name, Box<[u8]>)>,
        /// How much bytecode was ever taken.
        taken: usize,
        /// The states no thread works with now, and how many threads work.
        idle: Vec<Maker>,
        hands: usize,
    }

    /// What every runtime of the program shares.
    struct Workshop {
        store: Store,
        work: Mutex<Work>,
    }

    impl Workshop {
        /// The one there is, or `None` where the processor's code cannot be made.
        fn get() -> Option<&'static Workshop> {
            static ONE: OnceLock<Option<Workshop>> = OnceLock::new();
            ONE.get_or_init(|| {
                // SAFETY: it takes nothing, and gives null or a store that stays.
                let store = NonNull::new(unsafe { placewright_codegen_store() })?;
                Some(Workshop {
                    store: Store(store),
                    work: Mutex::default(),
                })
            })
            .as_ref()
        }

        fn work(&self) -> MutexGuard<'_, Work> {
            self.work.lock().unwrap_or_else(PoisonError::into_inner)
        }

        /// Makes what waits until nothing does, on a thread of its own.
        fn run(&self) {
            let maker = self.work().idle.pop().or_else(|| {
                // SAFETY: the store is one, and what is given is null or a new state.
                NonNull::new(unsafe { placewright_codegen_maker(self.store.0.as_ptr()) }).map(Maker)
            });
            loop {
                let mut work = self.work();
                let Some((name, bytecode)) = work.waiting.pop_front() else {
                    work.hands -= 1;
                    work.idle.extend(maker);
                    return;
                };
                drop(work);
                let made = maker.as_ref().is_some_and(|maker| {
                    // SAFETY: the state is this thread's alone, and the bytecode was made by
                    // this build's compiler, or was loaded by a runtime already, which asks
                    // the same of it.
                    unsafe {
                        placewright_codegen_make(
                            maker.0.as_ptr(),
                            name.as_ptr(),
                            bytecode.as_ptr().cast(),
                            bytecode.len(),
                        )
                    }
                });
                let progress = if made { Progress::Made } else { Progress::None };
                self.work().known.insert(name, progress);
            }
        }
    }

    /// The chunks of one runtime and what becomes of them.
    #[derive(Default)]
    pub(in crate::runtime) struct Native {
        runner: RefCell<Option<Runner>>,
        /// What was loaded before the host lent threads. Once the game steps, a host that
        /// has lent none has none to lend.
        early: RefCell<Vec<(Function, Rc<[u8]>)>>,
        /// The chunks whose code is still to be made.
        due: RefCell<Vec<(Function, Name)>>,
        /// How many functions have been given theirs.
        given: Cell<usize>,
    }

    impl Native {
        /// Has a state made just now take its code from the store all share.
        pub(in crate::runtime) fn join(lua: &Lua) {
            let Some(shop) = Workshop::get() else { return };
            // SAFETY: the state is new and `mlua`, built without its feature for it, has no
            // code made, so no other store is in its place.
            let joined: mlua::Result<()> = unsafe {
                lua.exec_raw((), |state| {
                    placewright_codegen_join(ffi::lua_mainthread(state), shop.store.0.as_ptr());
                })
            };
            debug_assert!(joined.is_ok());
        }

        pub(super) fn lend(&self, lua: &Lua, runner: Runner) {
            *self.runner.borrow_mut() = Some(runner);
            for (function, bytecode) in self.early.take() {
                self.loaded(lua, &function, &bytecode);
            }
        }

        /// Has code made of a chunk that was loaded just now, or gives it what there is.
        pub(in crate::runtime) fn loaded(
            &self,
            lua: &Lua,
            function: &Function,
            bytecode: &Rc<[u8]>,
        ) {
            let runner = self.runner.borrow();
            let Some(runner) = &*runner else {
                let early = (function.clone(), Rc::clone(bytecode));
                return self.early.borrow_mut().push(early);
            };
            let Some(shop) = Workshop::get() else { return };
            let name = name_of(bytecode);
            let mut work = shop.work();
            match work.known.get(&name) {
                Some(Progress::Made) => {
                    drop(work);
                    return self.give(lua, function, &name);
                }
                Some(Progress::None) => return,
                Some(Progress::Waiting) => {}
                None if work.taken + bytecode.len() > MOST_BYTECODE => return,
                None => {
                    work.taken += bytecode.len();
                    work.known.insert(name, Progress::Waiting);
                    work.waiting.push_back((name, bytecode[..].into()));
                }
            }
            self.due.borrow_mut().push((function.clone(), name));
            let begins = work.hands == 0 && !work.waiting.is_empty()
                || work.hands < HANDS && work.waiting.len() > work.hands * A_LOT;
            if begins {
                work.hands += 1;
                drop(work);
                runner(Box::new(|| shop.run()));
            }
        }

        /// Gives the chunks whose code has been made since the last time their code. No
        /// script may be running.
        pub(in crate::runtime) fn take(&self, lua: &Lua) {
            self.early.borrow_mut().clear();
            let mut due = self.due.borrow_mut();
            if due.is_empty() {
                return;
            }
            let Some(shop) = Workshop::get() else { return };
            let work = shop.work();
            due.retain(|(function, name)| match work.known.get(name) {
                Some(Progress::Made) => {
                    self.give(lua, function, name);
                    false
                }
                Some(Progress::Waiting) => true,
                Some(Progress::None) | None => false,
            });
        }

        pub(in crate::runtime) fn given(&self) -> usize {
            self.given.get()
        }

        /// Gives the functions of a chunk the code in the store under its name.
        fn give(&self, lua: &Lua, function: &Function, name: &Name) {
            let mut given = 0;
            // SAFETY: the function is at the top of the stack, where `exec_raw` put it, and
            // is taken away again. It is the main one of a chunk whose bytecode has this
            // name, and none of the chunk's functions has code, as each chunk is given it
            // once and in no other way. It raises no Lua error and keeps no hold of the
            // state.
            let done: mlua::Result<()> = unsafe {
                lua.exec_raw(function, |state| {
                    given = placewright_codegen_take(state, name.as_ptr());
                    ffi::lua_pop(state, 1);
                })
            };
            debug_assert!(done.is_ok());
            self.given.set(self.given.get() + given as usize);
        }
    }
}
