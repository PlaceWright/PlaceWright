//! `DataStoreService`, `MemoryStoreService` and `MessagingService` from Luau, over
//! the in-process roles.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use placewright_core::DataModel;
use placewright_roles::{
    DataRequest, DataResult, DataStore, GameId, InProcessMemoryHub, InProcessMessageHub,
    MemoryDataStore, MemoryKey, MemoryRequest, MemoryStore, RequestId,
};
use placewright_script::{OutputLevel, Runtime, Stores};

const STEP: f64 = 1.0 / 60.0;

type Lines = Rc<RefCell<Vec<(OutputLevel, String)>>>;

struct Game {
    runtime: Runtime,
    lines: Lines,
}

impl Game {
    fn printed(&self) -> Vec<String> {
        self.lines
            .borrow()
            .iter()
            .filter(|(level, _)| *level == OutputLevel::Print)
            .map(|(_, text)| text.clone())
            .collect()
    }

    fn errors(&self) -> Vec<String> {
        self.lines
            .borrow()
            .iter()
            .filter(|(level, _)| *level == OutputLevel::Error)
            .map(|(_, text)| text.clone())
            .collect()
    }

    fn run(&self, source: &str) {
        self.runtime.run_source("Test", source);
    }

    fn steps(&self, n: usize) {
        for _ in 0..n {
            self.runtime.step(STEP);
        }
    }
}

/// A runtime with no stores, its output captured.
fn bare() -> Game {
    let model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let lines = Lines::default();
    let sink = {
        let lines = Rc::clone(&lines);
        move |level: OutputLevel, text: &str| lines.borrow_mut().push((level, text.to_owned()))
    };
    let runtime = Runtime::new(Rc::new(RefCell::new(model)), sink).unwrap();
    Game { runtime, lines }
}

/// What the stores of a test share: a memory store and messaging, and the memory
/// store's clock, which the test moves.
struct Backing {
    messaging: InProcessMessageHub,
    memory: InProcessMemoryHub,
    clock: Arc<AtomicU64>,
}

fn backing() -> Backing {
    let clock = Arc::new(AtomicU64::new(1_000));
    let read = Arc::clone(&clock);
    Backing {
        messaging: InProcessMessageHub::new(),
        memory: InProcessMemoryHub::new(Box::new(move || read.load(Ordering::SeqCst))),
        clock,
    }
}

fn game_with(backing: &Backing, data: Box<dyn DataStore>) -> Game {
    let game = bare();
    game.runtime.set_stores(Stores {
        game: GameId(7),
        data,
        messaging: Box::new(backing.messaging.connect()),
        memory: Box::new(backing.memory.connect()),
        unix_ms: Box::new(|| 1_700_000_000_500),
    });
    game
}

fn game() -> (Game, Backing) {
    let backing = backing();
    let game = game_with(&backing, Box::new(MemoryDataStore::new()));
    (game, backing)
}

#[test]
fn a_data_store_sets_gets_increments_and_removes() {
    let (game, _backing) = game();
    game.run(
        r#"
        local store = game:GetService("DataStoreService"):GetDataStore("Coins")
        assert(store == game:GetService("DataStoreService"):GetDataStore("Coins", "global"))
        print("missing", store:GetAsync("ann"))
        local version = store:SetAsync("ann", {coins = 5, items = {"sword", "shield"}})
        print("version", typeof(version))
        local saved = store:GetAsync("ann")
        print("saved", saved.coins, saved.items[1], saved.items[2], #saved.items)
        print("incremented", store:IncrementAsync("bob"), store:IncrementAsync("bob", 4))
        local new = store:UpdateAsync("ann", function(old, info)
            old.coins += 1
            return old
        end)
        print("updated", new.coins)
        print("cancelled", store:UpdateAsync("ann", function() return nil end), store:GetAsync("ann").coins)
        print("removed", store:RemoveAsync("ann").coins, store:GetAsync("ann"))
        local other = game:GetService("DataStoreService"):GetDataStore("Coins", "other")
        print("scoped", other:GetAsync("bob"))
        "#,
    );
    game.steps(30);
    assert_eq!(game.errors(), Vec::<String>::new());
    assert_eq!(
        game.printed(),
        [
            "missing nil",
            "version string",
            "saved 5 sword shield 2",
            "incremented 1 5",
            "updated 6",
            "cancelled nil 6",
            "removed 6 nil",
            "scoped nil",
        ]
    );
}

#[test]
fn a_data_store_refuses_what_it_cannot_keep_and_pcall_catches_it() {
    let (game, _backing) = game();
    game.run(
        r#"
        local store = game:GetService("DataStoreService"):GetDataStore("Things")
        local function try(f, ...)
            local ok, message = pcall(f, ...)
            print(ok, message)
        end
        try(function() store:SetAsync("", 1) end)
        try(function() store:SetAsync(string.rep("k", 51), 1) end)
        try(function() store:SetAsync("k", workspace) end)
        try(function() store:SetAsync("k", {1, 2, x = 3}) end)
        try(function() store:SetAsync("k", 0/0) end)
        try(function() store:SetAsync("k", nil) end)
        try(function() store:SetAsync("k", "a") store:IncrementAsync("k") end)
        try(function() store:IncrementAsync("n", 1.5) end)
        try(function() store:UpdateAsync("k", function() error("no thanks") end) end)
        try(function() store:UpdateAsync("k", function() task.wait() return 1 end) end)
        try(function() game:GetService("DataStoreService"):GetDataStore(string.rep("n", 51)) end)
        print("still", store:GetAsync("k"))
        "#,
    );
    game.steps(30);
    let printed = game.printed();
    let expected = [
        "Key name can't be empty.",
        "Key name exceeds the 50 character limit.",
        "Can't store Instance in DataStore.",
        "Can't store a table with both array and dictionary keys in DataStore.",
        "Can't store NaN or infinity in DataStore.",
        "Argument 2 missing or nil",
        "the value under the key is not an integer, so it cannot be incremented",
        "IncrementAsync's delta must be an integer",
        "no thanks",
        "UpdateAsync's transform function cannot yield",
        "DataStore name exceeds the 50 character limit.",
    ];
    assert_eq!(printed.len(), expected.len() + 1, "{printed:#?}");
    for (line, words) in printed.iter().zip(expected) {
        assert!(line.starts_with("false"), "{line}");
        assert!(line.contains(words), "`{line}` should say `{words}`");
    }
    assert_eq!(printed.last().unwrap(), "still a");
    assert_eq!(game.errors(), Vec::<String>::new());
}

/// A data store that has another server write a key just before the first checked
/// write of it, as a server elsewhere might.
struct Meddling {
    inner: MemoryDataStore,
    meddled: bool,
}

impl DataStore for Meddling {
    fn request(&mut self, request: DataRequest) -> RequestId {
        if let (DataRequest::WriteIf { key, .. }, false) = (&request, self.meddled) {
            self.meddled = true;
            self.inner
                .request(DataRequest::Set(key.clone(), b"100".to_vec()));
        }
        self.inner.request(request)
    }

    fn poll(&mut self) -> Vec<(RequestId, DataResult)> {
        // The meddler's own reply is under an id nobody waits on.
        self.inner.poll()
    }
}

#[test]
fn an_update_that_loses_runs_its_transform_again_on_what_is_there() {
    let backing = backing();
    let store = Meddling {
        inner: MemoryDataStore::new(),
        meddled: false,
    };
    let game = game_with(&backing, Box::new(store));
    game.run(
        r#"
        local store = game:GetService("DataStoreService"):GetDataStore("Count")
        local seen = {}
        local new = store:UpdateAsync("n", function(old)
            table.insert(seen, tostring(old))
            return (old or 0) + 1
        end)
        print(table.concat(seen, ","), new, store:GetAsync("n"))
        "#,
    );
    game.steps(30);
    assert_eq!(game.errors(), Vec::<String>::new());
    assert_eq!(game.printed(), ["nil,100 101 101"]);
}

#[test]
fn a_hash_map_sets_gets_updates_removes_and_expires() {
    let (game, backing) = game();
    game.run(
        r#"
        local map = game:GetService("MemoryStoreService"):GetHashMap("Lobby")
        print("new", map:SetAsync("room", {size = 2}, 10))
        print("again", map:SetAsync("room", {size = 3}, 10))
        print("got", map:GetAsync("room").size)
        print("updated", map:UpdateAsync("room", function(old) old.size *= 2 return old end, 10).size)
        map:RemoveAsync("room")
        print("removed", map:GetAsync("room"))
        map:SetAsync("short", "soon gone", 5)
        print("before", map:GetAsync("short"))
        _G.later = function() print("after", map:GetAsync("short")) end
        print("bad", pcall(function() map:SetAsync("x", 1, 0) end))
        print("bad", pcall(function() map:SetAsync("x", 1, 3888001) end))
        print("big", pcall(function() map:SetAsync("x", string.rep("a", 40000), 5) end))
        "#,
    );
    game.steps(30);
    backing.clock.fetch_add(6_000, Ordering::SeqCst);
    game.run("task.spawn(_G.later)");
    game.steps(5);
    assert_eq!(game.errors(), Vec::<String>::new());
    let printed = game.printed();
    assert_eq!(
        printed[..6],
        [
            "new false",
            "again true",
            "got 3",
            "updated 6",
            "removed nil",
            "before soon gone",
        ]
    );
    assert!(printed[6].starts_with("bad false") && printed[6].contains("between 0 and 3,888,000"));
    assert!(printed[7].starts_with("bad false") && printed[7].contains("between 0 and 3,888,000"));
    assert!(printed[8].starts_with("big false") && printed[8].contains("32 KB"));
    assert_eq!(printed[9], "after nil");
}

#[test]
fn a_hash_map_update_that_loses_runs_again() {
    let (game, backing) = game();
    let mut other = backing.memory.connect();
    game.run(
        r#"
        local map = game:GetService("MemoryStoreService"):GetHashMap("Counter")
        local calls = 0
        local new = map:UpdateAsync("n", function(old)
            calls += 1
            return (old or 0) + 1
        end, 60)
        print(calls, new)
        "#,
    );
    // The read is answered and the checked write asked for in the first step.
    game.steps(1);
    other.request(MemoryRequest::Set {
        key: MemoryKey::new(GameId(7), "Counter", "n"),
        value: b"41".to_vec(),
        expires: Duration::from_secs(60),
    });
    assert_eq!(other.poll().len(), 1);
    game.steps(10);
    assert_eq!(game.errors(), Vec::<String>::new());
    assert_eq!(game.printed(), ["2 42"]);
}

#[test]
fn messages_reach_subscribers_until_they_disconnect() {
    let backing = backing();
    let one = game_with(&backing, Box::new(MemoryDataStore::new()));
    let two = game_with(&backing, Box::new(MemoryDataStore::new()));
    two.run(
        r#"
        local messaging = game:GetService("MessagingService")
        _G.connection = messaging:SubscribeAsync("news", function(message)
            print("got", message.Data.text, message.Sent)
        end)
        print("subscribed", typeof(_G.connection), _G.connection.Connected)
        "#,
    );
    two.steps(3);
    one.run(
        r#"
        game:GetService("MessagingService"):PublishAsync("news", {text = "hello"})
        print("published")
        "#,
    );
    for _ in 0..5 {
        one.steps(1);
        two.steps(1);
    }
    two.run(
        r#"
        _G.connection:Disconnect()
        print("connected", _G.connection.Connected)
        "#,
    );
    two.steps(3);
    one.run(r#"game:GetService("MessagingService"):PublishAsync("news", {text = "late"})"#);
    for _ in 0..5 {
        one.steps(1);
        two.steps(1);
    }
    assert_eq!(one.errors(), Vec::<String>::new());
    assert_eq!(two.errors(), Vec::<String>::new());
    assert_eq!(one.printed(), ["published"]);
    assert_eq!(
        two.printed(),
        [
            "subscribed RBXScriptConnection true",
            "got hello 1700000000.5",
            "connected false"
        ]
    );
}

#[test]
fn messaging_refuses_what_breaks_its_limits() {
    let (game, _backing) = game();
    game.run(
        r#"
        local messaging = game:GetService("MessagingService")
        print(pcall(function() messaging:PublishAsync(string.rep("t", 81), 1) end))
        print(pcall(function() messaging:PublishAsync("t", string.rep("a", 1100)) end))
        print(pcall(function() messaging:PublishAsync("t", print) end))
        "#,
    );
    game.steps(10);
    let printed = game.printed();
    assert!(printed[0].starts_with("false") && printed[0].contains("1 to 80 characters"));
    assert!(printed[1].starts_with("false") && printed[1].contains("1024 bytes"));
    assert!(printed[2].starts_with("false") && printed[2].contains("Can't store function"));
}

#[test]
fn a_client_cannot_reach_the_stores() {
    let game = bare();
    game.runtime.follow_server();
    game.run(
        r#"
        print(pcall(function() game:GetService("DataStoreService"):GetDataStore("x") end))
        print(pcall(function() game:GetService("MemoryStoreService"):GetHashMap("x") end))
        print(pcall(function() game:GetService("MessagingService"):PublishAsync("x", 1) end))
        "#,
    );
    let printed = game.printed();
    assert!(
        printed[0].ends_with("DataStore can't be accessed from client"),
        "{printed:?}"
    );
    assert!(printed[1].ends_with("MemoryStoreService must be called from server"));
    assert!(printed[2].ends_with("MessagingService must be called from server"));
}

#[test]
fn a_runtime_given_no_stores_says_so() {
    let game = bare();
    game.run(
        r#"print(pcall(function() game:GetService("DataStoreService"):GetDataStore("x") end))"#,
    );
    assert!(game.printed()[0].contains("started with no stores"));
}
