//! Listing stores, keys, versions and sorted entries, a page at a time.

use super::{Backing, HOUR_MS};

#[test]
fn stores_and_keys_are_listed_in_pages() {
    let game = Backing::new().game();
    game.check(
        r#"
        for _, name in {"b", "a", "c", "ab"} do
            data:GetDataStore(name):SetAsync("k", 1)
        end
        data:GetGlobalDataStore():SetAsync("k", 1)
        data:GetOrderedDataStore("ordered"):SetAsync("k", 1)
        local pages = data:ListDataStoresAsync("", 3)
        assert(pages:IsA("DataStoreListingPages") and not pages.IsFinished)
        local function names(field)
            local names = {}
            for _, item in pages:GetCurrentPage() do
                table.insert(names, item[field])
            end
            return table.concat(names, ",")
        end
        assert(names("DataStoreName") == "a,ab,b")
        local item = pages:GetCurrentPage()[1]
        assert(item.ClassName == "DataStoreInfo" and item.CreatedTime == 1700000000500)
        assert(pages.Cursor == "b")
        local from = data:ListDataStoresAsync("", 3, pages.Cursor)
        assert(#from:GetCurrentPage() == 1 and from.IsFinished and from.Cursor == "")
        pages:AdvanceToNextPageAsync()
        assert(names("DataStoreName") == "c" and pages.IsFinished)
        fails("No pages to advance to.", function() pages:AdvanceToNextPageAsync() end)
        pages = data:ListDataStoresAsync("a")
        assert(names("DataStoreName") == "a,ab" and pages.IsFinished)

        local store = data:GetDataStore("Keys", "gold")
        for _, name in {"b", "a", "c"} do
            store:SetAsync(name, 1)
        end
        data:GetDataStore("Keys"):SetAsync("a", 1)
        store:RemoveAsync("b")
        pages = store:ListKeysAsync("", 2)
        assert(pages:IsA("DataStoreKeyPages") and names("KeyName") == "a,b")
        assert(pages:GetCurrentPage()[1].ClassName == "DataStoreKey")
        pages:AdvanceToNextPageAsync()
        assert(names("KeyName") == "c")
        pages = store:ListKeysAsync("", 0, "", true)
        assert(names("KeyName") == "a,c")
        pages = store:ListKeysAsync("c")
        assert(names("KeyName") == "c")
        local options = Instance.new("DataStoreOptions")
        options.AllScopes = true
        pages = data:GetDataStore("Keys", "", options):ListKeysAsync()
        assert(names("KeyName") == "global/a,gold/a,gold/b,gold/c")
        fails("106: PageSize must be within a predefined range.", function()
            store:ListKeysAsync("", 101)
        end)
        "#,
    );
}

#[test]
fn versions_are_listed_both_ways_and_between_times() {
    let backing = Backing::new();
    let game = backing.game();
    for value in 1..=3 {
        game.check(&format!(r#"data:GetDataStore("a"):SetAsync("k", {value})"#));
        backing.pass(HOUR_MS);
    }
    game.check(
        r#"
        local store = data:GetDataStore("a")
        store:RemoveAsync("k")
        local function values(...)
            local pages = store:ListVersionsAsync("k", ...)
            assert(pages.ClassName == "DataStoreVersionPages")
            local values = {}
            while true do
                for _, item in pages:GetCurrentPage() do
                    assert(item.ClassName == "DataStoreObjectVersionInfo")
                    local value = store:GetVersionAsync("k", item.Version)
                    table.insert(values, if item.IsDeleted then "gone" else tostring(value))
                end
                if pages.IsFinished then
                    return table.concat(values, ",")
                end
                pages:AdvanceToNextPageAsync()
            end
        end
        assert(values() == "1,2,3,gone", values())
        assert(values(Enum.SortDirection.Descending, 0, 0, 1) == "gone,3,2,1")
        local start, hour = 1700000000500, 3600000
        assert(values(Enum.SortDirection.Ascending, start + 1, start + 2 * hour) == "2,3")
        fails("106: PageSize", function() store:ListVersionsAsync("k", nil, 0, 0, 1025) end)
        "#,
    );
}

#[test]
fn an_ordered_store_is_read_in_order() {
    let game = Backing::new().game();
    game.check(
        r#"
        local store = data:GetOrderedDataStore("Points")
        for name, points in {ann = 3, bob = -1, cat = 3, dan = 10} do
            store:SetAsync(name, points)
        end
        local function rows(...)
            local pages = store:GetSortedAsync(...)
            assert(pages.ClassName == "DataStorePages")
            local rows = {}
            while true do
                for _, row in pages:GetCurrentPage() do
                    table.insert(rows, `{row.key}={row.value}`)
                end
                if pages.IsFinished then
                    return table.concat(rows, " ")
                end
                pages:AdvanceToNextPageAsync()
            end
        end
        assert(rows(true, 2) == "bob=-1 ann=3 cat=3 dan=10", rows(true, 2))
        assert(rows(false, 1) == "dan=10 cat=3 ann=3 bob=-1", rows(false, 1))
        assert(rows(true, 50, 0, 3) == "ann=3 cat=3")
        assert(rows(true, 50, nil, 0) == "bob=-1")
        fails("106: PageSize", function() store:GetSortedAsync(true, 0) end)
        fails("106: PageSize", function() store:GetSortedAsync(true, 101) end)
        fails("106: MinValue must be an integer.", function() store:GetSortedAsync(true, 1, 1.5) end)
        fails("106: MaxValue must be an integer.", function() store:GetSortedAsync(true, 1, 1, "x") end)
        fails("107: MaxValue must be greater", function() store:GetSortedAsync(true, 1, 2, 1) end)
        "#,
    );
}

#[test]
fn what_a_listing_gives_is_freed_once_no_script_holds_it() {
    let game = Backing::new().game();
    game.check(
        r#"
        local store = data:GetDataStore("a")
        for n = 1, 20 do
            store:SetAsync(tostring(n), n)
        end
        local _, kept = store:GetAsync("1")
        shared.kept = kept
        "#,
    );
    let count = || {
        game.runtime
            .model()
            .borrow()
            .instances_of("DataStoreKeyInfo")
            .count()
    };
    for _ in 0..60 {
        game.check(
            r#"
            local store = data:GetDataStore("a")
            for n = 1, 20 do
                store:GetAsync(tostring(n))
            end
            -- Enough to have the collector run.
            for _ = 1, 100 do
                string.rep("a", 10000)
            end
            "#,
        );
    }
    assert!(count() < 900, "{} of 1200", count());
    game.check("assert(shared.kept.Version and #shared.kept:GetUserIds() == 0)");
}
