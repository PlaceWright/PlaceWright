//! How many requests a server may make.

use placewright_script::OutputLevel;

use super::Backing;

#[test]
fn each_type_of_request_has_a_budget() {
    let game = Backing::new().game();
    game.check(
        r#"
        local Type = Enum.DataStoreRequestType
        local function left(kind) return data:GetRequestBudgetForRequestType(kind) end
        assert(left(Type.GetAsync) == 6000 and left(Type.GetSortedAsync) == 500)
        local store = data:GetDataStore("a")
        store:GetAsync("k")
        assert(left(Type.GetAsync) == 5999 and left(Type.StandardRead) == 5999)
        assert(left(Type.OrderedRead) == 6000)
        store:GetAsync("k")
        assert(left(Type.StandardRead) == 5999, "a cached read costs nothing")
        store:UpdateAsync("k", function() return 1 end)
        assert(left(Type.StandardRead) == 5998 and left(Type.StandardWrite) == 5999)
        store:RemoveAsync("k")
        assert(left(Type.StandardRemove) == 5999)
        store:ListKeysAsync()
        assert(left(Type.ListAsync) == 499)
        local ordered = data:GetOrderedDataStore("a")
        ordered:BatchGetAsync({"a", "b", "c"})
        assert(left(Type.OrderedRead) == 5997)
        fails("DataStoreRequestType", function() left(workspace) end)
        "#,
    );
}

#[test]
fn reads_past_the_budget_wait_their_turn_and_thirty_may_wait() {
    let game = Backing::new().game();
    game.check(
        r#"
        data:SetRateLimitForRequestType(Enum.DataStoreRequestType.StandardRead, 60, 0)
        local store = data:GetDataStore("a")
        shared.done, shared.refused = 0, 0
        for n = 1, 100 do
            task.spawn(function()
                local ok, message = pcall(store.GetAsync, store, tostring(n))
                if ok then
                    shared.done += 1
                else
                    assert(string.find(message, "301: GetAsync request dropped."), message)
                    shared.refused += 1
                end
            end)
        end
        assert(shared.refused == 10, shared.refused)
        "#,
    );
    let warned = game.of(OutputLevel::Warn);
    assert_eq!(warned.len(), 30);
    assert!(warned[0].contains("added to queue") && warned[0].ends_with("Key = 61"));
    game.check("assert(shared.done < 70, shared.done)");
    game.seconds(30.0);
    game.check("assert(shared.done == 90, shared.done)");
}

#[test]
fn a_list_past_its_budget_is_refused_at_once() {
    let game = Backing::new().game();
    game.check(
        r#"
        local Type = Enum.DataStoreRequestType
        data:SetRateLimitForRequestType(Type.StandardList, 1, 0)
        data:SetRateLimitForRequestType(Type.RemoveVersionAsync, 0, 0)
        data:ListDataStoresAsync()
        local store = data:GetDataStore("a")
        fails("ListKeysAsync request dropped. Request was throttled.", function() store:ListKeysAsync() end)
        fails("ListVersionsAsync request dropped.", function() store:ListVersionsAsync("k") end)
        fails("ListDataStoresAsync request dropped.", function() data:ListDataStoresAsync() end)
        fails("RemoveVersionAsync request dropped.", function() store:RemoveVersionAsync("k", "1") end)
        fails("proposed base limit 100 for DataStoreRequestType.GetAsync is out of range [0, 60].", function()
            data:SetRateLimitForRequestType(Type.GetAsync, 100, 0)
        end)
        fails("Does not apply to DataStoreRequestType.UpdateAsync.", function()
            data:SetRateLimitForRequestType(Type.UpdateAsync, 1, 0)
        end)
        "#,
    );
}

#[test]
fn a_write_keeps_its_place_behind_an_earlier_one_of_its_key() {
    let game = Backing::new().game();
    game.check(
        r#"
        local Type = Enum.DataStoreRequestType
        data:SetRateLimitForRequestType(Type.StandardWrite, 0, 0)
        shared.store = data:GetDataStore("a")
        task.spawn(function() shared.store:SetAsync("k", 1) end)
        task.spawn(function() shared.removed = shared.store:RemoveAsync("k") end)
        task.spawn(function() shared.other = {shared.store:RemoveAsync("other")} end)
        task.wait(0.2)
        assert(shared.other and shared.removed == nil)
        data:SetRateLimitForRequestType(Type.StandardWrite, 60, 0)
        "#,
    );
    game.seconds(2.0);
    game.check("assert(shared.removed == 1)");
}

#[test]
fn one_key_takes_four_megabytes_a_minute() {
    let game = Backing::new().game();
    game.check(
        r#"
        local store = data:GetDataStore("a")
        local big = string.rep("a", 3000000)
        store:SetAsync("k", big)
        task.spawn(function() store:SetAsync("k", big) shared.done = true end)
        -- Another key has room of its own.
        store:SetAsync("other", big)
        assert(not shared.done)
        "#,
    );
    game.seconds(35.0);
    game.check("assert(shared.done)");
}
