//! `DataStoreService`, `MemoryStoreService` and `MessagingService` from Luau, over
//! the in-process roles.

mod budgets;
mod data;
mod lists;
mod memory;
mod messaging;

use std::cell::RefCell;
use std::ops::Deref;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use placewright_core::DataModel;
use placewright_roles::{
    DataRequest, DataResult, DataStore, GameId, InProcessMemoryHub, InProcessMessageHub,
    MemoryDataStore, RequestId,
};
use placewright_script::{OutputLevel, Stores};

use crate::support::{self, FAILS, STEP};

/// When the tests' clock starts: 00:13 of a day, in milliseconds since 1970.
const START_MS: u64 = 1_700_000_000_500;

const HOUR_MS: u64 = 60 * 60 * 1000;

/// What each test's scripts have beside `fails`: the services by short names.
const PRELUDE: &str = r#"
    shared.data = game:GetService("DataStoreService")
    shared.memory = game:GetService("MemoryStoreService")
    shared.messaging = game:GetService("MessagingService")
"#;

/// A server of the game: a world with nothing in it.
struct Game(support::World);

impl Deref for Game {
    type Target = support::World;

    fn deref(&self) -> &support::World {
        &self.0
    }
}

impl Game {
    fn printed(&self) -> Vec<String> {
        self.of(OutputLevel::Print)
    }

    fn run(&self, source: &str) {
        self.runtime.run_source("Test", source);
    }

    /// Runs steps for this many seconds.
    fn seconds(&self, seconds: f64) {
        for _ in 0..(seconds / STEP).ceil() as usize {
            self.runtime.step(STEP);
        }
    }

    /// Runs a script that must reach its end without an error, giving it a second.
    #[track_caller]
    fn check(&self, source: &str) {
        self.clear();
        let source = format!(
            "local fails, data, memory, messaging = \
             shared.fails, shared.data, shared.memory, shared.messaging {source}\nprint('done')"
        );
        self.run(&source);
        self.seconds(1.0);
        self.assert_no_errors();
        let last = self.printed().last().cloned();
        assert_eq!(last.as_deref(), Some("done"), "the script did not finish");
    }
}

/// A runtime with no stores, its output captured.
fn bare() -> Game {
    let model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    Game(support::World::on(model))
}

/// What the servers of a test share, and the clock, which the test moves.
struct Backing {
    messaging: InProcessMessageHub,
    memory: InProcessMemoryHub,
    data: Rc<RefCell<MemoryDataStore>>,
    clock: Arc<AtomicU64>,
}

impl Backing {
    fn new() -> Backing {
        let clock = Arc::new(AtomicU64::new(START_MS));
        let read = Arc::clone(&clock);
        Backing {
            messaging: InProcessMessageHub::new(),
            memory: InProcessMemoryHub::new(Box::new(move || read.load(Ordering::SeqCst))),
            data: Rc::default(),
            clock,
        }
    }

    fn pass(&self, ms: u64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
    }

    /// A server of the game.
    fn game(&self) -> Game {
        self.game_with(Box::new(SharedData {
            store: Rc::clone(&self.data),
            asked: Vec::new(),
        }))
    }

    fn game_with(&self, data: Box<dyn DataStore>) -> Game {
        let game = bare();
        let clock = Arc::clone(&self.clock);
        game.runtime.set_stores(Stores {
            game: GameId(7),
            data,
            messaging: Box::new(self.messaging.connect()),
            memory: Box::new(self.memory.connect()),
            unix_ms: Box::new(move || clock.load(Ordering::SeqCst)),
            outside: Default::default(),
        });
        game.run(&format!("{FAILS}{PRELUDE}"));
        game
    }
}

/// One server's handle to a data store that several share.
struct SharedData {
    store: Rc<RefCell<MemoryDataStore>>,
    asked: Vec<(RequestId, DataResult)>,
}

impl DataStore for SharedData {
    fn request(&mut self, request: DataRequest) -> RequestId {
        let mut store = self.store.borrow_mut();
        let id = store.request(request);
        self.asked.extend(store.poll());
        id
    }

    fn poll(&mut self) -> Vec<(RequestId, DataResult)> {
        std::mem::take(&mut self.asked)
    }
}

#[test]
fn a_client_cannot_reach_the_stores() {
    let game = bare();
    game.runtime.follow_server();
    game.run(&format!("{FAILS}{PRELUDE}"));
    game.check(
        r#"
        fails("DataStore can't be accessed from client", function() data:GetDataStore("x") end)
        fails("DataStore can't be accessed from client", function() data:GetOrderedDataStore("x") end)
        fails("DataStore can't be accessed from client", function() data:ListDataStoresAsync() end)
        fails("MemoryStoreService can only be executed by game server", function() memory:GetQueue("x") end)
        fails("MessagingService can only be executed by game server", function() messaging:PublishAsync("x", 1) end)
        "#,
    );
}

#[test]
fn a_runtime_given_no_stores_says_so() {
    let game = bare();
    game.run(&format!("{FAILS}{PRELUDE}"));
    game.check(r#"fails("started with no stores", function() data:GetDataStore("x") end)"#);
}

#[test]
fn each_object_has_the_methods_of_its_own_class() {
    let game = Backing::new().game();
    game.check(
        r#"
        local standard, ordered = data:GetDataStore("a"), data:GetOrderedDataStore("a")
        assert(standard.ListKeysAsync and not pcall(function() return ordered.ListKeysAsync end))
        assert(ordered.GetSortedAsync and not pcall(function() return standard.GetSortedAsync end))
        assert(not pcall(function() return workspace.GetAsync end))
        fails("Expected ':' not '.'", standard.ListKeysAsync, ordered)
        fails("Expected ':' not '.'", memory:GetQueue("q").AddAsync, memory:GetHashMap("q"), 1, 1)
        "#,
    );
}
