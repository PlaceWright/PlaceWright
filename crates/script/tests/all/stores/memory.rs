//! Hash maps, sorted maps and queues.

use std::time::Duration;

use placewright_roles::{GameId, MemoryKey, MemoryRequest, MemoryStore, MemoryWrite};

use super::Backing;

#[test]
fn a_hash_map_sets_gets_updates_removes_and_expires() {
    let backing = Backing::new();
    let game = backing.game();
    game.check(
        r#"
        local map = memory:GetHashMap("Lobby")
        assert(map == memory:GetHashMap("Lobby") and map.ClassName == "MemoryStoreHashMap")
        assert(map:SetAsync("room", {size = 2}, 10) == false)
        assert(map:SetAsync("room", {size = 3}, 10) == true)
        assert(map:GetAsync("room").size == 3)
        assert(map:UpdateAsync("room", function(old) old.size *= 2 return old end, 10).size == 6)
        assert(map:UpdateAsync("room", function() return nil end, 10) == nil)
        map:RemoveAsync("room")
        assert(map:GetAsync("room") == nil)
        map:SetAsync("short", "soon gone", 5)
        assert(map:GetAsync("short") == "soon gone")
        local function set(words, ...)
            local args = {...}
            fails(words, function() map:SetAsync(table.unpack(args)) end)
        end
        set("InvalidRequest: expiration must be between 0 and 3,888,000", "x", 1, 0)
        set("InvalidRequest: expiration must be between 0 and 3,888,000", "x", 1, 3888001)
        set("ItemValueSizeTooLarge: Value size exceeds limit (32 KB).", "x", string.rep("a", 40000), 5)
        set("InvalidRequest: Can't store Instance in MemoryStore.", "x", workspace, 5)
        set("InvalidRequest: the key can't be empty", "", 1, 5)
        set("InvalidRequest: the key exceeds 128 characters", string.rep("k", 129), 1, 5)
        "#,
    );
    backing.pass(6_000);
    game.check(r#"assert(memory:GetHashMap("Lobby"):GetAsync("short") == nil)"#);
}

#[test]
fn an_update_that_loses_runs_again_and_gives_up_in_the_end() {
    let backing = Backing::new();
    let game = backing.game();
    let mut other = backing.memory.connect();
    let mut set = |value: &str| {
        other.request(MemoryRequest::Set(
            MemoryKey::new(GameId(7), "Counter", "n"),
            MemoryWrite::new(value, Duration::from_secs(60)),
        ));
        assert_eq!(other.poll().len(), 1);
    };
    game.run(
        r#"
        local map = shared.memory:GetHashMap("Counter")
        local calls = 0
        local new = map:UpdateAsync("n", function(old)
            calls += 1
            return (old or 0) + 1
        end, 60)
        print(calls, new)
        "#,
    );
    // The read is answered and the checked write asked for in the first step.
    game.runtime.step(super::STEP);
    set("41");
    game.seconds(0.2);
    assert_eq!(game.printed(), ["2 42"]);
    game.run(
        r#"
        local map = shared.memory:GetHashMap("Counter")
        print(select(2, pcall(function() map:UpdateAsync("n", function() return 1 end, 60) end)))
        "#,
    );
    for n in 0..30 {
        game.runtime.step(super::STEP);
        set(&n.to_string());
    }
    let last = game.printed().pop().unwrap();
    assert!(last.contains("DataUpdateConflict"), "{last}");
}

#[test]
fn a_hash_map_is_listed_in_pages() {
    let game = Backing::new().game();
    game.check(
        r#"
        local map = memory:GetHashMap("Many")
        for n = 1, 5 do
            map:SetAsync("k" .. n, n, 60)
        end
        local pages = map:ListItemsAsync(2)
        assert(pages.ClassName == "MemoryStoreHashMapPages")
        local sum, count = 0, 0
        while true do
            count += 1
            for _, item in pages:GetCurrentPage() do
                assert(item.key == "k" .. item.value)
                sum += item.value
            end
            if pages.IsFinished then break end
            pages:AdvanceToNextPageAsync()
        end
        assert(sum == 15 and count == 3)
        fails("InvalidRequest: count must be from 1 to 200", function() map:ListItemsAsync(201) end)
        "#,
    );
}

#[test]
fn a_sorted_map_is_in_the_order_of_its_sort_keys() {
    let game = Backing::new().game();
    game.check(
        r#"
        local map = memory:GetSortedMap("Board")
        assert(map ~= memory:GetHashMap("Board") and map.ClassName == "MemoryStoreSortedMap")
        assert(map:SetAsync("none", 1, 60) == false)
        map:SetAsync("text", 2, 60, "b")
        map:SetAsync("ten", 3, 60, 10)
        map:SetAsync("two", 4, 60, 2)
        map:SetAsync("also", 5, 60, 2)
        local value, key = map:GetAsync("text")
        assert(value == 2 and key == "b" and map:GetSizeAsync() == 5)
        local function range(...)
            local keys = {}
            for _, item in map:GetRangeAsync(...) do
                table.insert(keys, item.key)
            end
            return table.concat(keys, ",")
        end
        local Up, Down = Enum.SortDirection.Ascending, Enum.SortDirection.Descending
        assert(range(Up, 200) == "also,two,ten,text,none", range(Up, 200))
        assert(range(Down, 2) == "none,text")
        assert(range(Up, 10, {sortKey = 2}) == "ten,text,none")
        assert(range(Up, 10, {key = "also", sortKey = 2}, {sortKey = "b"}) == "two,ten")
        assert(range(Down, 10, nil, {key = "none"}) == "text,ten,two,also")
        assert(map:GetRangeAsync(Up, 1)[1].sortKey == 2)
        local value, key = map:UpdateAsync("two", function(value, key)
            return value + 1, key + 100
        end, 60)
        assert(value == 5 and key == 102 and range(Up, 1) == "also")
        map:RemoveAsync("also")
        assert(range(Up, 1) == "ten")
        fails("count must be from 1 to 200", function() map:GetRangeAsync(Up, 0) end)
        fails("a sort key must be", function() map:SetAsync("x", 1, 60, true) end)
        fails("a bound has a key", function() map:GetRangeAsync(Up, 1, {}) end)
        "#,
    );
}

#[test]
fn a_queue_is_read_by_priority_and_hides_what_was_read() {
    let backing = Backing::new();
    let game = backing.game();
    game.check(
        r#"
        local queue = memory:GetQueue("Players", 10)
        assert(queue == memory:GetQueue("Players", 10) and queue ~= memory:GetQueue("Players"))
        queue:AddAsync("first", 60)
        queue:AddAsync("second", 60)
        queue:AddAsync("urgent", 60, 5)
        local items, id = queue:ReadAsync(2)
        assert(items[1] == "urgent" and items[2] == "first" and #items == 2)
        assert(queue:GetSizeAsync() == 3 and queue:GetSizeAsync(true) == 1)
        queue:RemoveAsync(id)
        assert(queue:GetSizeAsync() == 1)
        local none, no_id = queue:ReadAsync(2, true, 0)
        assert(#none == 0 and no_id == nil)
        assert(queue:ReadAsync(1)[1] == "second")
        assert(#queue:ReadAsync(1, false, 0) == 0)
        fails("count must be from 1 to 100", function() queue:ReadAsync(101) end)
        fails("the id was not given by ReadAsync", function() queue:RemoveAsync("x") end)
        "#,
    );
    // What was read and not removed comes back.
    backing.pass(11_000);
    game.check(r#"assert(memory:GetQueue("Players", 10):ReadAsync(1, false, 0)[1] == "second")"#);
}

#[test]
fn a_read_waits_for_items_and_looks_every_two_seconds() {
    let backing = Backing::new();
    let (one, two) = (backing.game(), backing.game());
    one.run(
        r#"
        local queue = shared.memory:GetQueue("Work")
        task.spawn(function() print("got", queue:ReadAsync(1)[1]) end)
        task.spawn(function()
            local start = time()
            print("gave up", #queue:ReadAsync(5, true, 3), time() - start < 3.1)
        end)
        "#,
    );
    one.seconds(1.0);
    two.check(r#"memory:GetQueue("Work"):AddAsync("job", 60)"#);
    assert!(one.printed().is_empty());
    one.seconds(3.0);
    let mut printed = one.printed();
    printed.sort();
    assert_eq!(printed, ["gave up 0 true", "got job"]);
}

#[test]
fn a_server_has_a_thousand_request_units_a_minute() {
    let game = Backing::new().game();
    game.check(
        r#"
        local map = memory:GetSortedMap("a")
        for n = 1, 100 do
            task.spawn(function() map:SetAsync(tostring(n), n, 60) end)
        end
        task.wait()
        -- Each item listed is a unit.
        for _ = 1, 9 do
            map:GetRangeAsync(Enum.SortDirection.Ascending, 100)
        end
        fails("TotalRequestsOverLimit", function()
            for _ = 1, 10 do map:GetAsync("1") end
        end)
        "#,
    );
}
