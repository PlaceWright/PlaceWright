//! What a host gives a runtime at startup, and how it runs scripts and ends the game.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};

use crate::runtime::{clock, closing, starting, Code, Outcome, Runtime};

impl Runtime {
    /// Gives the runtime the time of day: seconds since the start of 1970, UTC. From
    /// then on `os.time`, `os.date`, `tick` and `DateTime.now` tell it, `os.clock` reads
    /// the clock of [`set_clock`](Self::set_clock), and local time is that of the
    /// machine's time zone. A runtime given none tells its simulated seconds, from zero,
    /// so that a run is the same each time.
    pub fn set_wall_clock(&self, now: impl Fn() -> f64 + 'static) {
        self.shared.clock.set(Rc::new(now));
        if let Ok(offset) = clock::machine_offset(&self.shared.machine_os) {
            self.shared.clock.set_offset(offset);
        }
    }

    /// Gives the runtime the player's time zone, where the machine's cannot be asked, as
    /// in a browser: how many seconds local time is ahead of UTC at a moment, given in
    /// seconds since 1970. Call it after [`set_wall_clock`](Self::set_wall_clock).
    pub fn set_local_offset(&self, offset: impl Fn(f64) -> f64 + 'static) {
        self.shared.clock.set_offset(Rc::new(offset));
    }

    /// Seeds what is random without a seed of the script's own: `math.random`,
    /// `Random.new()`, `BrickColor.random` and the choice of a spawn. Without it they
    /// follow a fixed sequence.
    pub fn set_random_seed(&self, seed: u64) {
        // Fails only if `math.randomseed` were gone, and scripts cannot remove it.
        let _ = crate::values::random::seed(&self.shared, seed);
    }

    /// Gives back the memory of what no script holds any more, now and not as it goes on. It
    /// stops the game for a moment, so it is for when the system runs short.
    pub fn collect_garbage(&self) {
        // A script's `__gc` is never run, so nothing can fail; and nothing would be lost.
        let _ = self.lua.gc_collect();
    }

    /// Has all that scripts asked of the data store carried out while the game stands still:
    /// what waits for its budget is sent, and who waits for an answer that has come goes on.
    /// The host calls it again until it says that nothing is waited for any more.
    pub fn settle_data(&self) -> bool {
        crate::stores::settle(&self.shared, &self.lua);
        self.resumption_point();
        // Looked at only now that who was answered has gone on, as they may have asked again.
        crate::stores::is_settled(&self.shared)
    }

    /// The tree this runtime is bound to.
    pub fn model(&self) -> &Rc<RefCell<DataModel>> {
        &self.shared.model
    }

    /// Runs a chunk of source in a new thread, and then a resumption point: deferred
    /// threads and deferred signals run before this returns. `script` is not set. If
    /// the chunk yields, the scheduler resumes it in a later [`step`](Self::step).
    pub fn run_source(&self, chunk_name: &str, source: &str) -> Outcome {
        let code = Code::Text(source.to_owned());
        let outcome = self.shared.start(&self.lua, chunk_name, &code, None);
        self.resumption_point();
        outcome
    }

    /// Runs a file of source as [`run_source`](Self::run_source) does, with `script` set to
    /// a new instance of `class` that is named after the file and is not in the tree.
    pub fn run_file(&self, path: &str, source: &str, class: &str) -> Outcome {
        let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let name = file.rsplit_once('.').map_or(file, |(name, _)| name);
        let script = {
            let mut model = self.shared.model.borrow_mut();
            let made = model.create(class).ok();
            if let Some(id) = made {
                let _ = model.set(id, "Name", Value::string(name));
            }
            made
        };
        let code = Code::Text(source.to_owned());
        let outcome = self.shared.start(&self.lua, path, &code, script);
        self.resumption_point();
        outcome
    }

    /// Runs this place's server scripts: starts each enabled `Script` under `Workspace`
    /// and `ServerScriptService`, and those whose `RunContext` is Server under
    /// `ReplicatedStorage` too, each in its own thread with `script` set and its full name
    /// as chunk name. From then on a script that arrives there, or is enabled, starts when
    /// that is delivered, and one that is disabled or destroyed is stopped: its threads
    /// never run again and its connections end. Returns how many were started now. Client
    /// scripts start with [`start_client_scripts`](Self::start_client_scripts). A
    /// resumption point follows the last script.
    pub fn start_scripts(&self) -> usize {
        let started = starting::start_server(&self.shared, &self.lua);
        self.resumption_point();
        started
    }

    /// Makes `player` this runtime's local player and starts its client scripts: each
    /// enabled `LocalScript`, and each `Script` whose `RunContext` is Client, in the
    /// player's `PlayerScripts`, `PlayerGui` or `Backpack`, in its character, or in
    /// `ReplicatedFirst`. A `Script` whose `RunContext` is Client runs in `Workspace`,
    /// `ReplicatedStorage` and the starter containers of `StarterPlayer` too. Those of
    /// `ReplicatedFirst` start first, then `game.Loaded` fires, and then the others start.
    /// From then on each starts and stops as [`start_scripts`](Self::start_scripts) says.
    /// Returns how many started now. A resumption point follows.
    ///
    /// Whether a runtime has a local player is the host's decision at startup; a
    /// runtime that is never given one never runs a client script.
    pub fn start_client_scripts(&self, player: InstanceId) -> usize {
        crate::interface::gui::attach(&self.shared, player);
        let first = starting::start_first(&self.shared, &self.lua, player);
        self.resumption_point();
        crate::teleport::arrived(&self.shared);
        self.resumption_point();
        starting::loaded(&self.shared, player);
        self.resumption_point();
        let started = starting::start_client(&self.shared, &self.lua, player);
        self.resumption_point();
        crate::world::streaming::started(&self.shared);
        self.resumption_point();
        first + started
    }

    /// Makes the interface in `player`'s `PlayerGui` the one that is laid out, drawn and
    /// pointed at, and starts none of the player's scripts: for a host that shows a piece of
    /// an interface by itself.
    pub fn show_interface(&self, player: InstanceId) {
        crate::interface::gui::attach(&self.shared, player);
        self.resumption_point();
    }

    /// Gives a game server's runtime the roles behind `DataStoreService`,
    /// `MemoryStoreService` and `MessagingService`. The host does it at startup,
    /// before the place's scripts start. Each [`step`](Self::step) then polls them
    /// and resumes the threads their answers are for. A runtime given none refuses
    /// the services' calls, in a client's words if it [follows a
    /// server](Self::follow_server).
    pub fn set_stores(&self, mut stores: crate::Stores) {
        self.set_outside(std::mem::take(&mut stores.outside));
        self.shared.stores.set(stores);
    }

    /// Gives a game server's runtime its way to the web and the developer's text filter,
    /// as [`set_stores`](Self::set_stores) does with what comes with the stores.
    pub fn set_outside(&self, outside: crate::Outside) {
        self.shared.services.set(outside);
    }

    /// Gives the runtime the host's simulated world, which answers what scripts ask of
    /// parts: `Workspace:Raycast` and the other queries, a part's assembly and its
    /// mass. Without one nothing is anywhere.
    pub fn set_world(&self, world: Rc<dyn placewright_core::world::PartWorld>) {
        self.shared.world.set(world);
    }

    /// Begins the end of the game: `game.Close` fires and each function a script gave to
    /// `game:BindToClose` starts, all at once. The host goes on stepping until
    /// [`is_closed`](Self::is_closed), or for as long as it will wait.
    pub fn begin_close(&self) {
        closing::begin(&self.shared, &self.lua);
        self.resumption_point();
    }

    /// Whether every function that was to run at the end has ended.
    pub fn is_closed(&self) -> bool {
        closing::is_over(&self.shared)
    }
}
