//! Reading and writing the keys of data stores.

use placewright_roles::{DataRequest, DataResult, DataStore, MemoryDataStore, RequestId, Write};

use super::{Backing, HOUR_MS, START_MS};

#[test]
fn a_data_store_sets_gets_increments_and_removes() {
    let game = Backing::new().game();
    game.check(
        r#"
        local store = data:GetDataStore("Coins")
        assert(store == data:GetDataStore("Coins", "global") and store.Name == "Coins")
        assert(#table.pack(store:GetAsync("ann")) == 0 and store:GetAsync("ann") == nil)
        local version = store:SetAsync("ann", {coins = 5, items = {"sword", "shield"}})
        local saved, info = store:GetAsync("ann")
        assert(saved.coins == 5 and #saved.items == 2 and saved.items[2] == "shield")
        assert(info:IsA("DataStoreKeyInfo") and info.Version == version)
        assert(store:IncrementAsync("bob") == 1 and store:IncrementAsync("bob", 4) == 5)
        local new, newer = store:UpdateAsync("ann", function(old, before)
            assert(before.Version == version)
            old.coins += 1
            return old
        end)
        assert(new.coins == 6 and newer.Version ~= version)
        assert(store:UpdateAsync("ann", function() return nil end) == nil)
        assert(store:GetAsync("ann").coins == 6)
        local removed, last = store:RemoveAsync("ann")
        assert(removed.coins == 6 and last.Version == newer.Version)
        assert(store:GetAsync("ann") == nil and store:RemoveAsync("ann") == nil)
        assert(data:GetDataStore("Coins", "other"):GetAsync("bob") == nil)
        store:SetAsync("false", false)
        assert(store:GetAsync("false") == false)
        "#,
    );
}

#[test]
fn a_value_is_refused_if_it_would_lose_something() {
    let game = Backing::new().game();
    game.check(
        r#"
        local store = data:GetDataStore("Things")
        local function set(words, value)
            fails(words, function() store:SetAsync("k", value) end)
        end
        fails("101: Key name can't be empty.", function() store:SetAsync("", 1) end)
        fails("102: Key name exceeds the 50 character limit.", function()
            store:SetAsync(string.rep("k", 51), 1)
        end)
        set("104: Can't store Instance in DataStore.", workspace)
        set("104: Can't store Vector3 in DataStore.", {Vector3.zero})
        set("104: Can't store this value in DataStore: a table is either", {1, 2, x = 3})
        set("104: Can't store this value in DataStore: a string must be valid UTF-8", "\255")
        set("Argument 2 missing or nil", nil)
        set("105: Serialized value exceeds 4MB limit.", string.rep("a", 4194303))
        store:SetAsync("k", string.rep("a", 4194302))
        "#,
    );
    game.check(
        r#"
        local store = data:GetDataStore("Other")
        local function update(words, f)
            fails(words, function() store:UpdateAsync("k", f) end)
        end
        store:SetAsync("k", "a")
        fails("not an integer", function() store:IncrementAsync("k") end)
        fails("delta must be an integer", function() store:IncrementAsync("n", 1.5) end)
        update("no thanks", function() error("no thanks") end)
        update("cannot yield", function() task.wait() return 1 end)
        update("103: Can't allow function in DataStore.", function() return print end)
        assert(store:GetAsync("k") == "a")
        store:SetAsync("huge", {math.huge, b = nil})
        assert(store:GetAsync("huge")[1] == math.huge)
        store:SetAsync("buffer", buffer.fromstring("raw"))
        assert(buffer.tostring(store:GetAsync("buffer")) == "raw")
        "#,
    );
}

#[test]
fn names_and_scopes_are_checked() {
    let game = Backing::new().game();
    game.check(
        r#"
        local long = string.rep("n", 51)
        fails("DataStore name can't be empty string", function() data:GetDataStore("") end)
        fails("DataStore name is too long", function() data:GetDataStore(long) end)
        fails("DataStore scope can't be empty string", function() data:GetDataStore("a", "") end)
        fails("DataStore scope is too long", function() data:GetOrderedDataStore("a", long) end)
        assert(data:GetGlobalDataStore() == data:GetGlobalDataStore())
        data:GetGlobalDataStore():SetAsync("k", 1)
        assert(data:GetGlobalDataStore():GetAsync("k") == 1)
        "#,
    );
}

#[test]
fn a_store_of_all_scopes_names_the_scope_in_the_key() {
    let game = Backing::new().game();
    game.check(
        r#"
        local options = Instance.new("DataStoreOptions")
        assert(options.AllScopes == false)
        options:SetExperimentalFeatures({v2 = true})
        options.AllScopes = true
        fails("scope should be an empty string", function() data:GetDataStore("a", "b", options) end)
        local all = data:GetDataStore("a", "", options)
        data:GetDataStore("a", "gold"):SetAsync("ann", 1)
        assert(all:GetAsync("gold/ann") == 1)
        all:SetAsync("global/b/c", 2)
        assert(data:GetDataStore("a"):GetAsync("b/c") == 2)
        fails("scope/key", function() all:SetAsync("ann", 1) end)
        "#,
    );
}

#[test]
fn a_value_carries_user_ids_and_metadata() {
    let backing = Backing::new();
    let game = backing.game();
    game.check(
        r#"
        local store = data:GetDataStore("Notes")
        local options = Instance.new("DataStoreSetOptions")
        assert(next(options:GetMetadata()) == nil)
        options:SetMetadata({colour = "red", size = 2})
        assert(options:GetMetadata().colour == "red")
        store:SetAsync("k", 1, {12, 34}, options)
        local _, info = store:GetAsync("k")
        assert(info:GetMetadata().size == 2 and #info:GetUserIds() == 2)
        assert(info:GetUserIds()[2] == 34)
        assert(info.CreatedTime == 1700000000500 and info.UpdatedTime == 1700000000500)
        "#,
    );
    backing.pass(1000);
    game.check(
        r#"
        local store = data:GetDataStore("Notes")
        local _, info = store:UpdateAsync("k", function(value, before)
            return value + 1, before:GetUserIds(), {colour = "blue"}
        end)
        assert(info:GetMetadata().colour == "blue" and info:GetUserIds()[1] == 12)
        assert(info.CreatedTime == 1700000000500 and info.UpdatedTime == 1700000001500)
        local options = Instance.new("DataStoreIncrementOptions")
        options:SetMetadata({by = "script"})
        store:IncrementAsync("k", 1, {56}, options)
        local _, info = store:GetAsync("k")
        assert(info:GetMetadata().by == "script" and info:GetUserIds()[1] == 56)
        -- What a write does not give is not kept.
        store:SetAsync("k", 5)
        local _, info = store:GetAsync("k")
        assert(next(info:GetMetadata()) == nil and #info:GetUserIds() == 0)
        "#,
    );
    game.check(
        r#"
        local store = data:GetDataStore("Notes")
        local options = Instance.new("DataStoreSetOptions")
        fails("Unable to cast Array to Dictionary", function() options:SetMetadata({1}) end)
        fails("Unable to cast double to Dictionary", function() options:SetMetadata(1) end)
        local function over(most, metadata)
            options:SetMetadata(metadata)
            fails(`511: Metadata attribute size exceeds {most} limit.`, function()
                store:SetAsync("k", 1, nil, options)
            end)
        end
        over(50, {[string.rep("k", 51)] = 1})
        over(250, {k = string.rep("v", 251)})
        over(300, {a = string.rep("v", 200), b = string.rep("v", 200)})
        fails("513: Attribute userId format is invalid.", function() store:SetAsync("k", 1, {"x"}) end)
        fails("513: Attribute metadata format is invalid.", function()
            store:UpdateAsync("k", function() return 1, nil, "x" end)
        end)
        "#,
    );
}

#[test]
fn a_key_read_is_given_again_for_four_seconds() {
    let backing = Backing::new();
    let (one, two) = (backing.game(), backing.game());
    one.check(r#"assert(data:GetDataStore("a"):GetAsync("k") == nil)"#);
    two.check(r#"data:GetDataStore("a"):SetAsync("k", 1)"#);
    one.check(
        r#"
        local store = data:GetDataStore("a")
        assert(store:GetAsync("k") == nil)
        local options = Instance.new("DataStoreGetOptions")
        assert(options.UseCache == true)
        options.UseCache = false
        assert(store:GetAsync("k", options) == 1)
        assert(store:GetAsync("k") == 1)
        "#,
    );
    two.check(r#"data:GetDataStore("a"):SetAsync("k", 2)"#);
    one.seconds(4.0);
    one.check(
        r#"
        local store = data:GetDataStore("a")
        assert(store:GetAsync("k") == 2)
        -- What is written here is what the next read gives.
        store:SetAsync("k", {3})
        local value = store:GetAsync("k")
        value[1] = 4
        assert(store:GetAsync("k")[1] == 3)
        "#,
    );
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
            let write = Write::new("100", START_MS);
            self.inner.request(DataRequest::Set(key.clone(), write));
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
    let game = Backing::new().game_with(Box::new(Meddling {
        inner: MemoryDataStore::new(),
        meddled: false,
    }));
    game.check(
        r#"
        local store = data:GetDataStore("Count")
        local seen = {}
        local new = store:UpdateAsync("n", function(old)
            table.insert(seen, tostring(old))
            return (old or 0) + 1
        end)
        assert(table.concat(seen, ",") == "nil,100" and new == 101)
        assert(store:GetAsync("n") == 101)
        "#,
    );
}

/// A data store whose answers come at every so many polls, as a disk's come when they may.
struct Slow {
    inner: MemoryDataStore,
    every: u32,
    polls: u32,
}

impl DataStore for Slow {
    fn request(&mut self, request: DataRequest) -> RequestId {
        self.inner.request(request)
    }

    fn poll(&mut self) -> Vec<(RequestId, DataResult)> {
        self.polls += 1;
        match self.polls.is_multiple_of(self.every) {
            true => self.inner.poll(),
            false => Vec::new(),
        }
    }
}

/// A script that was answered goes on, and may save more, before its game is at rest.
#[test]
fn a_game_that_stands_still_is_settled_once_each_script_has_gone_on() {
    for every in 1..5 {
        let game = Backing::new().game_with(Box::new(Slow {
            inner: MemoryDataStore::new(),
            every,
            polls: 0,
        }));
        game.run(
            r#"
            local store = shared.data:GetDataStore("Saves")
            store:SetAsync("first", 1)
            store:SetAsync("second", 2)
            print("saved")
            "#,
        );
        let turns = (1..50).find(|_| game.runtime.settle_data());
        assert!(turns.is_some(), "it never settled");
        assert_eq!(game.printed(), ["saved"], "answered at every {every}");
    }
}

#[test]
fn an_older_version_can_be_read_and_removed() {
    let backing = Backing::new();
    let game = backing.game();
    game.check(r#"shared.first = data:GetDataStore("a"):SetAsync("k", "one", {7})"#);
    backing.pass(HOUR_MS);
    game.check(r#"shared.second = data:GetDataStore("a"):SetAsync("k", "two")"#);
    backing.pass(HOUR_MS);
    game.check(
        r#"
        local store = data:GetDataStore("a")
        local value, info = store:GetVersionAsync("k", shared.first)
        assert(value == "one" and info.Version == shared.first and info:GetUserIds()[1] == 7)
        assert(store:GetVersionAsync("k", "999") == nil)
        fails("is not a version", function() store:GetVersionAsync("k", "x") end)
        local start = 1700000000500
        assert(store:GetVersionAtTimeAsync("k", start + 1) == "one")
        assert(store:GetVersionAtTimeAsync("k", start + 3600000) == "two")
        assert(store:GetVersionAtTimeAsync("k", start - 1) == nil)
        local words = "Timestamp must be positive and not more than ten minutes in the future."
        fails(words, function() store:GetVersionAtTimeAsync("k", 0) end)
        fails(words, function() store:GetVersionAtTimeAsync("k", start + 7200000 + 600001) end)
        store:RemoveVersionAsync("k", shared.first)
        assert(store:GetVersionAsync("k", shared.first) == nil)
        assert(store:GetAsync("k") == "two")
        store:RemoveVersionAsync("k", shared.second)
        assert(store:GetAsync("k") == nil)
        "#,
    );
}

#[test]
fn an_ordered_store_holds_whole_numbers_and_no_info() {
    let game = Backing::new().game();
    game.check(
        r#"
        local store = data:GetOrderedDataStore("Points")
        assert(store ~= data:GetDataStore("Points") and store.ClassName == "OrderedDataStore")
        store:SetAsync("ann", 5)
        local value, info = store:GetAsync("ann")
        assert(value == 5 and info == nil)
        assert(data:GetDataStore("Points"):GetAsync("ann") == nil)
        assert(store:IncrementAsync("ann", -7) == -2)
        store:UpdateAsync("ann", function(old, before)
            assert(old == -2 and before == nil)
            return 9
        end)
        fails("104: Can't store string in DataStore.", function() store:SetAsync("ann", "x") end)
        fails("104: Can't store 1.5 in DataStore.", function() store:SetAsync("ann", 1.5) end)
        fails("103: Can't allow table in DataStore.", function()
            store:UpdateAsync("ann", function() return {} end)
        end)
        store:SetAsync("bob", 1)
        local both = store:BatchGetAsync({"ann", "bob", "eve", "ann"})
        assert(both.ann.value == 9 and both.bob.value == 1 and both.eve == nil)
        fails("1 to 100 keys", function() store:BatchGetAsync({}) end)
        fails("only supported on OrderedDataStore", function()
            data:GetDataStore("Points"):BatchGetAsync({"ann"})
        end)
        assert(store:RemoveAsync("ann") == 9 and store:GetAsync("ann") == nil)
        "#,
    );
}

#[test]
fn a_watched_key_tells_of_changes_here_at_once_and_elsewhere_within_a_minute() {
    let backing = Backing::new();
    let (one, two) = (backing.game(), backing.game());
    one.check(
        r#"
        local store = data:GetDataStore("a")
        store:SetAsync("k", 0)
        shared.seen = {}
        shared.connection = store:OnUpdate("k", function(value)
            table.insert(shared.seen, tostring(value))
        end)
        task.wait(0.1)
        assert(#shared.seen == 0 and shared.connection.Connected)
        store:SetAsync("k", 1)
        store:SetAsync("other", 1)
        task.wait()
        assert(table.concat(shared.seen, ",") == "1")
        "#,
    );
    two.check(r#"data:GetDataStore("a"):RemoveAsync("k")"#);
    one.seconds(61.0);
    one.check(
        r#"
        assert(table.concat(shared.seen, ",") == "1,nil", table.concat(shared.seen, ","))
        shared.connection:Disconnect()
        assert(not shared.connection.Connected)
        data:GetDataStore("a"):SetAsync("k", 2)
        task.wait()
        assert(#shared.seen == 2)
        "#,
    );
}
