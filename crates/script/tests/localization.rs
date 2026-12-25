//! `LocalizationService`, `LocalizationTable` and `Translator` from Luau, and the words
//! of the interface in the player's language. The answers are what Studio gives.

mod support;

use placewright_core::Value;
use support::World;

const PRELUDE: &str = r#"
    _G.fails = function(words, f, ...)
        local ok, message = pcall(f, ...)
        assert(not ok, "it should fail with: " .. words)
        assert(string.find(tostring(message), words, 1, true), tostring(message))
    end
    _G.is = function(a, b)
        assert(a == b, `{a} is not {b}`)
    end
    _G.service = game:GetService("LocalizationService")
    _G.make = function(entries, parent, source)
        local made = Instance.new("LocalizationTable")
        made.SourceLocaleId = source or "en-us"
        made:SetEntries(entries)
        made.Parent = parent
        return made
    end
"#;

fn world() -> World {
    let world = World::played();
    world.printed(PRELUDE);
    world
}

fn ok(world: &World, source: &str) {
    world.printed(source);
}

#[test]
fn a_tables_entries_are_read_and_changed() {
    let world = world();
    ok(
        &world,
        r#"
        local t = _G.make({
            { Key = "K1", Source = "Hello", Context = "", Example = "a sign",
              Values = { ["ES_mx"] = "Hola", de = "Hallo" } },
        })
        local e = t:GetEntries()
        _G.is(#e, 1)
        _G.is(e[1].Key, "K1") _G.is(e[1].Source, "Hello") _G.is(e[1].Example, "a sign")
        _G.is(e[1].Values["es-mx"], "Hola")
        _G.is(t:GetString("de", "K1"), "Hallo")
        _G.fails('LocalizationTable entry with key "K1" does not contain locale "en-us"',
            t.GetString, t, "en-us", "K1")
        _G.fails('LocalizationTable does not contain key "nope"', t.GetString, t, "de", "nope")

        t:SetEntryValue("K1", "", "", "fr", "Bonjour")
        t:SetEntryKey("K1", "", "", "K2")
        t:SetEntrySource("K2", "", "", "Hello there")
        t:SetEntryContext("K2", "", "", "Shop.Sign")
        t:SetEntryExample("K2", "", "", "another")
        e = t:GetEntries()[1]
        _G.is(e.Key, "K2") _G.is(e.Source, "Hello there") _G.is(e.Context, "Shop.Sign")
        _G.is(e.Example, "another") _G.is(e.Values.fr, "Bonjour")

        t:SetEntry("K3", "en-us", "Bye")
        t:SetEntry("K3", "de", "Tschüss")
        _G.is(t:GetEntries()[2].Source, "Bye")
        _G.is(t:GetString("de", "K3"), "Tschüss")
        _G.fails("The modified entry would conflict with an existing entry.",
            t.SetEntryKey, t, "K3", "", "", "K2")

        t:RemoveEntryValue("K2", "", "", "fr")
        _G.is(t:GetEntries()[1].Values.fr, nil)
        t:RemoveTargetLocale("de")
        _G.is(t:GetEntries()[1].Values.de, nil) _G.is(t:GetEntries()[2].Values.de, nil)
        t:RemoveKey("K3")
        _G.is(#t:GetEntries(), 1)
        t:RemoveEntry("K2", "", "")
        _G.is(#t:GetEntries(), 0)

        _G.fails("entries was not an array.", t.SetEntries, t, "x")
        _G.fails('Entry at index 1 had was missing "Values".', t.SetEntries, t, { { Key = "a" } })
        _G.fails("Cannot create entry with empty source text and no key.",
            t.SetEntryValue, t, "", "", "", "de", "x")
        _G.fails("Argument 1 missing or nil", t.SetContents, t)
        "#,
    );
}

#[test]
fn contents_are_what_the_place_file_holds() {
    let world = world();
    ok(
        &world,
        r#"
        local t = _G.make({ { Key = "A", Source = 'say "hi"', Values = { de = "sag\nhallo" } } })
        t.Name = "Kept" t.Parent = workspace
        local other = Instance.new("LocalizationTable")
        other:SetContents(t:GetContents())
        _G.is(other:GetString("de", "A"), "sag\nhallo")
        _G.fails("JSON parse error: Invalid value.", other.SetContents, other, "{")
        _G.is(other:GetString("de", "A"), "sag\nhallo")
        _G.is(t:Clone():GetString("de", "A"), "sag\nhallo")
        _G.fails("Contents is not a valid member of LocalizationTable", function() return t.Contents end)
        "#,
    );
    let model = world.runtime.model().borrow();
    let table = model
        .find_first_child(model.service("Workspace").unwrap(), "Kept")
        .unwrap()
        .unwrap();
    assert_eq!(
        model.get(table, "Contents"),
        Ok(Value::string(
            r#"[{"key":"A","source":"say \"hi\"","values":{"de":"sag\nhallo"}}]"#
        ))
    );
}

#[test]
fn a_translator_gives_a_key_or_a_text_in_its_language() {
    let world = world();
    ok(
        &world,
        r#"
        local t = _G.make({
            { Key = "Coins", Source = "You have {n:int} coins",
              Values = { de = "Du hast {n:int} Münzen", ["es-es"] = "Tienes {n:int} monedas" } },
            { Key = "", Source = "Open", Context = "Shop.Door", Values = { de = "Geöffnet" } },
            { Key = "", Source = "Open", Values = { de = "Öffnen" } },
            { Key = "Plain", Source = "Only here", Values = {} },
        }, _G.service)
        local de = t:GetTranslator("de")
        assert(de:IsA("Translator"))
        _G.is(de.LocaleId, "de")
        _G.is(de:FormatByKey("Coins", { n = 5 }), "Du hast 5 Münzen")
        _G.is(de:Translate(game, "You have 12 coins"), "Du hast 12 Münzen")
        _G.is(de:Translate(game, "in no table"), "in no table")
        -- The entry whose context is where the text is shown.
        local shop = Instance.new("Folder") shop.Name = "Shop"
        local door = Instance.new("Folder") door.Name = "Door" door.Parent = shop
        _G.is(de:Translate(door, "Open"), "Geöffnet")
        -- Where none is near, one that has a context comes before one that has not.
        _G.is(de:Translate(game, "Open"), "Geöffnet")
        -- Another country's, and the source's own.
        _G.is(t:GetTranslator("es"):FormatByKey("Coins", { n = 1 }), "Tienes 1 monedas")
        _G.is(t:GetTranslator("en-gb"):FormatByKey("Plain"), "Only here")
        _G.fails("Key Plain not found for locale de", de.FormatByKey, de, "Plain")
        _G.fails("Key nope not found for locale de", de.FormatByKey, de, "nope")
        _G.fails("Context must be an Instance.", de.Translate, de, "x", "Open")
        -- What changes later is seen.
        t:SetEntryValue("Plain", "", "", "de", "Nur hier")
        _G.is(de:FormatByKey("Plain"), "Nur hier")
        "#,
    );
}

#[test]
fn tables_in_tables_are_asked_in_order() {
    let world = world();
    ok(
        &world,
        r#"
        local entry = function(key, text)
            return { Key = key, Source = "", Values = { de = text } }
        end
        local outer = _G.make({ entry("a", "outer"), entry("b", "outer") }, _G.service)
        local inner = _G.make({ entry("a", "inner") }, outer)
        _G.make({ entry("a", "second"), entry("c", "second") }, _G.service)
        local all = _G.service:GetTranslatorForLocaleAsync("de")
        _G.is(all:FormatByKey("a"), "inner")
        _G.is(all:FormatByKey("b"), "outer")
        _G.is(all:FormatByKey("c"), "second")
        -- A table's own translator looks in it and what it is in.
        local own = inner:GetTranslator("de")
        _G.is(own:FormatByKey("a"), "inner") _G.is(own:FormatByKey("b"), "outer")
        _G.fails("Key c not found", own.FormatByKey, own, "c")
        _G.is(outer:GetTranslator("de"):FormatByKey("a"), "outer")
        _G.is(#_G.service:GetTableEntries(), 3)
        _G.is(next(_G.service:GetCorescriptLocalizations()), nil)
        "#,
    );
}

#[test]
fn a_player_has_the_language_of_the_machine() {
    let world = world();
    let player = world.service("Players");
    let player = world.runtime.model().borrow().children(player).unwrap()[0];
    world.printed(
        r#"
        local p = game.Players:GetPlayers()[1]
        _G.is(p.LocaleId, "en-us")
        _G.is(_G.service:GetCountryRegionForPlayerAsync(p), "XX")
        _G.translator = _G.service:GetTranslatorForPlayerAsync(p)
        _G.is(_G.service:GetTranslatorForPlayer(p).LocaleId, "en-us")
        _G.fails("Argument 1 missing or nil",
            _G.service.GetTranslatorForPlayerAsync, _G.service)
        "#,
    );
    world.runtime.set_locale("de_AT.UTF-8");
    world.runtime.set_player_locale(player, "de_AT.UTF-8");
    world.steps(1);
    world.printed(
        r#"
        local p = game.Players:GetPlayers()[1]
        _G.is(_G.service.SystemLocaleId, "de-at")
        _G.is(_G.service.RobloxLocaleId, "de-de")
        _G.is(p.LocaleId, "de-de")
        _G.is(_G.service:GetCountryRegionForPlayerAsync(p), "AT")
        _G.is(_G.translator.LocaleId, "de-de")
        "#,
    );
    // What is no locale changes nothing.
    world.runtime.set_player_locale(player, "../../x");
    world.printed(r#"_G.is(game.Players:GetPlayers()[1].LocaleId, "de-de")"#);
}

#[test]
fn the_interface_is_shown_in_the_players_language() {
    let world = world();
    let players = world.service("Players");
    let player = world.runtime.model().borrow().children(players).unwrap()[0];
    world.runtime.set_player_locale(player, "de-DE");
    world.printed(
        r#"
        _G.table = _G.make({
            { Key = "", Source = "Shop", Values = { de = "Der ganze Laden" } },
            { Key = "", Source = "Coins: {1}", Values = { de = "Münzen: {1}" } },
        }, _G.service)
        local gui = Instance.new("ScreenGui")
        gui.Parent = game.Players:GetPlayers()[1].PlayerGui
        local label = function(text, parent)
            local label = Instance.new("TextLabel")
            label.Size = UDim2.fromOffset(400, 50)
            label.Text = text
            label.Parent = parent or gui
            return label
        end
        _G.gui = gui
        _G.label = label
        _G.shop = label("Shop")
        _G.coins = label("Coins: 3")
        _G.other = label("Other")
        _G.off = label("Shop") _G.off.AutoLocalize = false
        _G.box = Instance.new("TextBox")
        _G.box.Text = "Shop" _G.box.PlaceholderText = "Shop"
        _G.box.Parent = gui
        "#,
    );
    world.frame(&[]);
    world.printed(
        r#"
        _G.is(_G.shop.LocalizedText, "Der ganze Laden")
        _G.is(_G.shop.Text, "Shop")
        _G.is(_G.shop.ContentText, "Der ganze Laden")
        _G.is(_G.coins.LocalizedText, "Münzen: 3")
        _G.is(_G.other.LocalizedText, "Other")
        _G.is(_G.off.LocalizedText, "Shop")
        _G.is(_G.box.ContentText, "Shop")
        assert(_G.shop.TextBounds.X > _G.off.TextBounds.X)
        -- A new text is looked for at once, and one whose table changed by the next frame.
        _G.coins.Text = "Coins: 4"
        _G.is(_G.coins.LocalizedText, "Münzen: 4")
        _G.table:SetEntryValue("", "Shop", "", "de", "Laden")
        "#,
    );
    world.frame(&[]);
    world.printed(
        r#"
        _G.is(_G.shop.LocalizedText, "Laden")
        _G.gui.AutoLocalize = false
        _G.is(_G.shop.LocalizedText, "Shop")
        _G.gui.AutoLocalize = true
        _G.is(_G.shop.LocalizedText, "Laden")
        -- A table of its own comes first.
        _G.own = _G.make({ { Key = "", Source = "Shop", Values = { de = "Eigener" } } })
        _G.gui.RootLocalizationTable = _G.own
        _G.is(_G.shop.LocalizedText, "Eigener")
        _G.is(_G.coins.LocalizedText, "Münzen: 4")
        _G.is(#_G.service:GetTableEntries(_G.shop), 2)
        "#,
    );
    // Another language.
    world.runtime.set_player_locale(player, "en-US");
    world.frame(&[]);
    world.printed(r#"_G.is(_G.shop.LocalizedText, "Shop")"#);
    world.assert_no_errors();
}
