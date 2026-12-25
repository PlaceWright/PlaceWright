//! The ids scripts join to an asset prefix, worked out without running them: one test
//! for each way they are written. Every id is made up.

use crate::common;

use std::fmt::Write as _;
use std::path::Path;

use common::tree::{item, place_text, script, value, with_attribute, Item};
use placewright_packager::{inspect, AssetKind, PlaceReport};

/// What the packager finds in a place of these services.
fn place(name: &str, services: Vec<Item>) -> PlaceReport {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ids");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(format!("{name}.rbxlx"));
    std::fs::write(&path, place_text(&services)).unwrap();
    inspect(&path).unwrap().1
}

fn one_script(name: &str, source: &str) -> PlaceReport {
    let main = script("Script", "Main", source);
    place(name, vec![item("Workspace", "Workspace", vec![main])])
}

/// Every id found in scripts, in order, `?` after one that is only possible.
fn ids(report: &PlaceReport) -> String {
    let mut found: Vec<String> = report
        .uses
        .iter()
        .map(|used| {
            let id = placewright_packager::references::asset_id(&used.reference);
            let id = id.map_or(used.reference.clone(), |id| id.to_string());
            format!("{id}{}", if used.possible { "?" } else { "" })
        })
        .collect();
    found.dedup();
    found.join(" ")
}

/// Checks what each source gives: its ids, and the lines it makes ids on that cannot be
/// told.
fn check(name: &str, cases: &[(&str, &str)]) {
    for (n, (source, expected)) in cases.iter().enumerate() {
        let report = one_script(&format!("{name}-{n}"), source);
        assert_eq!(ids(&report), *expected, "{source}\n{report}");
        assert!(report.made.is_empty(), "{source}\n{:?}", report.made);
        assert!(report.refused.is_empty(), "{source}\n{:?}", report.refused);
    }
}

#[test]
fn a_variable_is_what_it_is_set_to() {
    check(
        "variable",
        &[
            ("local id = 101\ns.SoundId = 'rbxassetid://' .. id", "101"),
            ("local id = '101' s.SoundId = 'rbxassetid://' .. id", "101"),
            (
                "local a = 101 local b = a local c = tostring(b)\nprint('rbxassetid://' .. c)",
                "101",
            ),
            (
                "local id = 101 local function f() return 'rbxassetid://' .. id end",
                "101",
            ),
            (
                "local id id = 101 if x then id = 102 end print('rbxassetid://' .. id)",
                "101 102",
            ),
            ("id = 101 print('rbxassetid://' .. id)", "101"),
            (
                "local id = x and 101 or 102 print('rbxassetid://' .. id)",
                "101 102",
            ),
            (
                "local id = if x then 101 else 102 print('rbxassetid://' .. id)",
                "101 102",
            ),
            ("print('http://www.roblox.com/asset/?id=' .. (101))", "101"),
            (
                "local id = 101 print('http://www.roblox.com/asset/?id=' .. id .. '&x=1')",
                "101",
            ),
            // The prefix is what is in a variable.
            (
                "local PREFIX, id = 'rbxassetid://', 101\ns.SoundId = PREFIX .. id",
                "101",
            ),
            (
                "local C = { Prefix = 'rbxassetid://' } s.SoundId = C.Prefix .. 101",
                "101",
            ),
            ("local s = 'rbxassetid://' s ..= 101", "101"),
            ("print(table.concat({ 'rbxassetid://', 101 }))", "101"),
            (
                "local id: number, n: string? = 101 :: any\nprint('rbxassetid://' .. id)",
                "101",
            ),
        ],
    );
}

#[test]
fn formats_and_interpolated_strings_are_joins() {
    check(
        "format",
        &[
            (
                "local id = 101 print(string.format('rbxassetid://%d', id))",
                "101",
            ),
            (
                "local id = 101 print(('rbxassetid://%s'):format(id))",
                "101",
            ),
            (
                "local F = 'asset %s: rbxassetid://%d' print(F:format('a', 101))",
                "101",
            ),
            ("local id = 101 print(`rbxassetid://{id}`)", "101"),
            (
                "local t = { Id = 101 } print(`a {1} rbxassetid://{t.Id}&x`)",
                "101",
            ),
            (
                "local id = string.format('%d', 101) print('rbxassetid://' .. id)",
                "101",
            ),
        ],
    );
}

#[test]
fn a_loop_gives_everything_in_its_table() {
    check(
        "loop",
        &[
            ("local ids = { 101, '102' }\nfor _, id in ids do print('rbxassetid://' .. id) end", "101 102"),
            ("local ids = { 101, 102 } for _, id in ipairs(ids) do print(`rbxassetid://{id}`) end", "101 102"),
            ("local ids = { Sword = 101, Shield = 102 }\nfor name, id in pairs(ids) do print('rbxassetid://' .. id) end", "101 102"),
            ("local ids = { 101, 102 } for _, id in next, ids do print('rbxassetid://' .. id) end", "101 102"),
            ("local ids = { 101, 102 }\nfor i = 1, #ids do print('rbxassetid://' .. ids[i]) end", "101 102"),
            ("local ids = { 101, 102 } local id = ids[math.random(1, #ids)] print('rbxassetid://' .. id)", "101 102"),
            ("for _, id in { 101, 102 } do print('rbxassetid://' .. id) end", "101 102"),
            // The ids are the keys.
            ("local names = { [101] = 'Sword', [102] = 'Shield' }\nfor id, name in pairs(names) do print('rbxassetid://' .. id) end", "101 102"),
            ("local items = { { Id = 101, Price = 7000001 }, { Id = 102, Name = 'x' } }\nfor _, item in items do print('rbxassetid://' .. item.Id, 'rbxassetid://' .. item['Id']) end", "101 102"),
            ("local all = { Swords = { 101, 102 }, Shields = { 103 } }\nfor _, group in all do for _, id in group do print('rbxassetid://' .. id) end end", "101 102 103"),
            ("local ids = {} ids.A = 101 ids['B'] = 102 table.insert(ids, 103) ids[#ids + 1] = 104\nfor _, id in ids do print('rbxassetid://' .. id) end", "101 102 103 104"),
        ],
    );
}

#[test]
fn a_field_is_read_from_its_table() {
    let table = "local Ids = { Sword = 101, Shield = 102, ['Big Axe'] = 103 }\n";
    let nested = "local Ids = { Sounds = { Hit = 101 }, Images = { Big = 102 } }\n";
    let cases = [
        (table, "print('rbxassetid://' .. Ids.Sword)", "101"),
        (table, "print('rbxassetid://' .. Ids['Big Axe'])", "103"),
        (table, "print('rbxassetid://' .. Ids[key])", "101 102 103"),
        (
            table,
            "local k = 'Shield' print('rbxassetid://' .. Ids[k])",
            "102",
        ),
        (
            table,
            "local I = Ids print('rbxassetid://' .. (I.Sword or 104))",
            "101 104",
        ),
        (nested, "print('rbxassetid://' .. Ids.Sounds.Hit)", "101"),
        (
            nested,
            "print('rbxassetid://' .. Ids[kind][name])",
            "101 102",
        ),
        (
            nested,
            "local S = Ids.Sounds S.Run = 103 print('rbxassetid://' .. Ids.Sounds[n])",
            "101 103",
        ),
        (
            "local Ids = table.freeze({ A = 101 })\n",
            "print('rbxassetid://' .. Ids.A)",
            "101",
        ),
        (
            "_G.Ids = { A = 101 }\n",
            "print('rbxassetid://' .. _G.Ids.A)",
            "101",
        ),
    ];
    for (n, (table, more, expected)) in cases.into_iter().enumerate() {
        check(
            &format!("field-{n}"),
            &[(&format!("{table}{more}"), expected)],
        );
    }
}

#[test]
fn an_argument_is_what_the_calls_give() {
    check(
        "argument",
        &[
            ("local function play(id) s.SoundId = 'rbxassetid://' .. id end\nplay(101) play('102')", "101 102"),
            ("local Ids = { Sword = 101, Axe = 109 }\nlocal function play(id) print('rbxassetid://' .. id) end play(Ids.Sword)", "101"),
            ("local function asset(id) return 'rbxassetid://' .. id end\nd.Texture = asset(101)", "101"),
            ("local asset = function(id) return ('rbxassetid://%d'):format(id) end print(asset(101))", "101"),
            ("function asset(id) return 'rbxassetid://' .. id end print(asset(101))", "101"),
            ("local function pick(t) return t[1] end print('rbxassetid://' .. pick({ 101 }))", "101"),
            ("local M = {} function M.play(id) print('rbxassetid://' .. id) end\nfunction M:both(a, b) M.play(b) end M:both(1, 101)", "101"),
            ("local C = {} C.__index = C\nfunction C.new() local self = setmetatable({}, C) self.ids = { 101 } return self end\nfunction C:play(n) print('rbxassetid://' .. self.ids[n]) end\nC.new():play(1)", "101"),
            ("local function f(id) print('rbxassetid://' .. id) end task.spawn(f, 101) task.delay(1, f, 102)", "101 102"),
            ("local function f(n) if n == 0 then return 101 end return f(n - 1) end print('rbxassetid://' .. f(3))", "101"),
            ("local ok, id = pcall(function() return 101 end) print('rbxassetid://' .. id)", "101"),
        ],
    );
}

#[test]
fn the_kind_is_of_what_the_reference_comes_to() {
    let source = "local function asset(id) return 'rbxassetid://' .. id end\n\
        sound.SoundId = asset(101)\n\
        local item = { Image = asset(102) }\n\
        local ref = 'rbxassetid://' .. 103\n\
        anim.AnimationId = ref\n\
        local function show(ref) part.MeshId = ref end\n\
        show('rbxassetid://' .. tostring(104))\n\
        local Refs = { A = 'rbxassetid://105' }\n\
        sound.SoundId = Refs.A\n\
        print(asset(106))";
    let report = one_script("kinds", source);
    let kinds: Vec<_> = report.uses.iter().map(|used| used.kind).collect();
    use AssetKind::*;
    assert_eq!(
        kinds,
        [
            Some(Sound),
            Some(Image),
            Some(Animation),
            Some(Mesh),
            Some(Sound),
            None
        ],
        "{report}"
    );
}

/// A place with a module of ids, reached from a server script by `require`.
fn with_module(name: &str, module: &str, main: &str) -> PlaceReport {
    let modules = item(
        "Folder",
        "Modules",
        vec![script("ModuleScript", "Ids", module)],
    );
    let main = script("Script", "Main", main);
    let beside = script("ModuleScript", "Beside", "return { A = 109 }");
    place(
        name,
        vec![
            item("ReplicatedStorage", "ReplicatedStorage", vec![modules]),
            item(
                "ServerScriptService",
                "ServerScriptService",
                vec![main, beside],
            ),
        ],
    )
}

#[test]
fn a_module_is_what_it_returns() {
    let plain = "return { Sword = 101, Axe = 102 }";
    let sounds = "local M = {}\nM.Sounds = { Hit = 101 }\nM.Sounds.Run = 102\nreturn M";
    let built = "local M = {}\nM.Sounds = { Hit = 101 }\nfunction M.asset(id)\n\treturn 'rbxassetid://' .. id\nend\nreturn M";
    let cases = [
        (plain, "local Ids = require(game.ReplicatedStorage.Modules.Ids) print('rbxassetid://' .. Ids.Sword)", "101"),
        (plain, "local RS = game:GetService('ReplicatedStorage')\nlocal Ids = require(RS:WaitForChild('Modules').Ids)\nfor _, id in Ids do print('rbxassetid://' .. id) end", "101 102"),
        (plain, "print('rbxassetid://' .. require(script.Parent.Beside).A)", "109"),
        (plain, "print('rbxassetid://' .. require('./Beside').A)", "109"),
        (plain, "print('rbxassetid://' .. require('@game/ReplicatedStorage/Modules/Ids').Axe)", "102"),
        // Through a player, whom only running gives: the one module of that name.
        (plain, "print('rbxassetid://' .. require(game.Players.LocalPlayer.PlayerScripts.Ids).Axe)", "102"),
        (sounds, "local M = require(game.ReplicatedStorage.Modules.Ids) print('rbxassetid://' .. M.Sounds[name])", "101 102"),
        // The join is in the module and the ids in who calls it.
        (built, "local M = require(game.ReplicatedStorage.Modules.Ids) s.SoundId = M.asset(103)", "103"),
    ];
    for (n, (module, main, expected)) in cases.into_iter().enumerate() {
        let report = with_module(&format!("module-{n}"), module, main);
        assert_eq!(ids(&report), expected, "{main}\n{report}");
        assert!(report.made.is_empty(), "{main}\n{:?}", report.made);
    }
    let report = with_module("module-via", plain, cases[0].1);
    assert_eq!(
        report.uses[0].to_string(),
        "script ReplicatedStorage.Modules.Ids:1 (from table `Ids`, joined at \
         ServerScriptService.Main:1)"
    );
}

#[test]
fn a_roblox_ts_import_is_what_its_module_returns() {
    const TS: &str = "local TS = require(game:GetService('ReplicatedStorage'):WaitForChild('rbxts_include'):WaitForChild('RuntimeLib'))\n";
    let plain = "local Ids = { Sword = 101, Axe = 102 }\nreturn { Ids = Ids }";
    let built =
        "local function asset(id)\n\treturn 'rbxassetid://' .. id\nend\nreturn { asset = asset }";
    let from = "game:GetService('ReplicatedStorage'), 'Modules', 'Ids'";
    let cases = [
        (plain, format!("local Ids = TS.import(script, {from}).Ids print('rbxassetid://' .. Ids.Sword)"), "101"),
        (plain, format!("local _ids = TS.import(script, {from})\nlocal Ids = _ids.Ids\nprint(`rbxassetid://{{Ids.Axe}}`)"), "102"),
        (plain, "print('rbxassetid://' .. TS.import(script, script.Parent, 'Beside').A)".to_owned(), "109"),
        // From what only running gives: the one module of that name.
        (plain, "print('rbxassetid://' .. TS.import(script, player.PlayerScripts, 'Ids').Ids.Axe)".to_owned(), "102"),
        // The function is called by a variable of its own.
        (built, format!("local asset = TS.import(script, {from}).asset\ns.SoundId = asset(103)"), "103"),
    ];
    for (n, (module, main, expected)) in cases.into_iter().enumerate() {
        let report = with_module(&format!("import-{n}"), module, &format!("{TS}{main}"));
        assert_eq!(ids(&report), expected, "{main}\n{report}");
        assert!(report.made.is_empty(), "{main}\n{:?}", report.made);
    }
}

#[test]
fn a_roblox_ts_package_is_in_the_nearest_node_modules() {
    let package = |id: &str| {
        let out = script("ModuleScript", "out", &format!("return {{ Hit = {id} }}"));
        let package = item("Folder", "noises", vec![out]);
        let scope = item("Folder", "@rbxts", vec![package]);
        item("Folder", "node_modules", vec![scope])
    };
    let main = "local a = TS.import(script, TS.getModule(script, '@rbxts', 'noises').out)\n\
                print('rbxassetid://' .. a.Hit)";
    let near = item(
        "Folder",
        "Game",
        vec![script("Script", "Main", main), package("101")],
    );
    let report = place(
        "package",
        vec![
            item("ServerScriptService", "ServerScriptService", vec![near]),
            item(
                "ReplicatedStorage",
                "ReplicatedStorage",
                vec![package("102")],
            ),
        ],
    );
    assert_eq!(ids(&report), "101", "{report}");
}

#[test]
fn ids_kept_by_objects_are_read() {
    let part = || with_attribute(item("Part", "Door", vec![]), "SoundId", Some(101.0), "");
    let folder = || {
        let values = vec![
            value("IntValue", "Hit", "102"),
            value("StringValue", "Run", "103"),
            value("NumberValue", "Jump", "104"),
        ];
        item("Folder", "Sounds", values)
    };
    for (n, (source, expected)) in [
        (
            "print('rbxassetid://' .. script.Parent.Door:GetAttribute('SoundId'))",
            "101",
        ),
        (
            "print('rbxassetid://' .. hit.Parent:GetAttribute('SoundId'))",
            "101",
        ),
        (
            "print('rbxassetid://' .. workspace.Sounds.Hit.Value)",
            "102",
        ),
        (
            "print('rbxassetid://' .. workspace:FindFirstChild('Sounds').Run.Value)",
            "103",
        ),
        (
            "local v = character:WaitForChild('Jump') print('rbxassetid://' .. v.Value)",
            "104",
        ),
        (
            "for _, v in workspace.Sounds:GetChildren() do print('rbxassetid://' .. v.Value) end",
            "102 103 104",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let main = script("Script", "Main", source);
        let services = vec![item("Workspace", "Workspace", vec![part(), folder(), main])];
        let report = place(&format!("objects-{n}"), services);
        assert_eq!(ids(&report), expected, "{source}\n{report}");
        assert!(report.made.is_empty(), "{source}\n{:?}", report.made);
        assert_eq!(report.references, [], "they are no property's references");
    }

    // With no script: a name says enough for a guess, and a whole reference is sure.
    let guess = vec![
        with_attribute(item("Part", "A", vec![]), "SoundId", Some(7_000_001.0), ""),
        with_attribute(item("Part", "B", vec![]), "Any", None, "rbxassetid://105"),
        with_attribute(item("Part", "C", vec![]), "OwnerId", Some(7_000_002.0), ""),
        with_attribute(item("Part", "D", vec![]), "QuestId", Some(7_000_003.0), ""),
        value("IntValue", "MusicID", "7000004"),
        value("IntValue", "Music", "7000005"),
    ];
    let report = place("objects-guess", vec![item("Workspace", "Workspace", guess)]);
    assert_eq!(ids(&report), "7000001? 105 7000004?", "{report}");
    assert_eq!(
        report.uses[0].to_string(),
        "Workspace.A.SoundId (by its name alone)"
    );
}

#[test]
fn a_property_set_from_a_variable_is_followed() {
    check(
        "property",
        &[
            ("local id = 7000001 sound.SoundId = id", "7000001?"),
            (
                "local Ids = { A = 7000001 } anim.AnimationId = Ids.A",
                "7000001?",
            ),
            ("local t = { MeshId = tostring(7000001) }", "7000001?"),
            (
                "local ids = { 101 } for _, id in ids do game.InsertService:LoadAsset(id) end",
                "101?",
            ),
            ("local other = x.Texture decal.Texture = other", ""),
        ],
    );
}

#[test]
fn what_a_description_and_an_emote_name_by_number_is_found() {
    check(
        "description",
        &[
            (
                "local d = { HatAccessory = '7000001, 7000002', Height = 5 }",
                "7000001? 7000002?",
            ),
            ("description.GraphicTShirt = 7000001", "7000001?"),
            ("description:AddEmote('Wave', 103)", "103?"),
            (
                "description:SetEmotes({ Wave = { 103, 104 }, Point = { 105 } })",
                "103? 104? 105?",
            ),
            ("provider:GetKeyframeSequenceById(106, true)", "106?"),
            // Any script may keep a `Head` of its own.
            ("t.Head = 7000001", ""),
        ],
    );
}

#[test]
fn pictures_of_things_and_names_of_assets_are_found() {
    let found = |name: &str, source: &str| {
        let report = one_script(name, source);
        assert!(report.made.is_empty(), "{source}\n{:?}", report.made);
        let uses = report.uses.into_iter().map(|used| used.reference);
        uses.collect::<Vec<_>>()
    };
    assert_eq!(
        found(
            "by-name",
            "i.Image = 'rbxgameasset://Images/My 100% Potion'"
        ),
        ["rbxgameasset://Images/My 100% Potion"]
    );
    assert_eq!(
        found(
            "thumb",
            "i.Image = 'rbxthumb://type=Asset&w=150&h=150&id=' .. 101"
        ),
        ["rbxthumb://type=Asset&w=150&h=150&id=101"]
    );
    // Our own figure stands for every person.
    let face = "i.Image = 'rbxthumb://type=AvatarHeadShot&id=' .. p.UserId .. '&w=48&h=48'";
    assert!(found("face", face).is_empty());
}

#[test]
fn what_running_alone_tells_is_said_with_why() {
    for (n, (source, why)) in [
        ("local function play(id) print('rbxassetid://' .. id) end", "the id is an argument of the function `play`, and no call of it was found"),
        ("local s = game:GetService('DataStoreService'):GetDataStore('a')\nlocal id = s:GetAsync('k') print('rbxassetid://' .. id)", "the id comes from a data store"),
        ("local ok, d = pcall(function() return store:GetAsync('k') end) print('rbxassetid://' .. d.Id)", "the id comes from a data store"),
        ("remote.OnServerEvent:Connect(function(player, id) print('rbxassetid://' .. id) end)", "the id comes from a remote event or function"),
        ("remote.OnServerInvoke = function(player, id) print('rbxassetid://' .. id) end", "the id comes from a remote event or function"),
        ("print('rbxassetid://' .. remote:InvokeServer())", "the id comes from a remote event or function"),
        ("part.Touched:Connect(function(id) print('rbxassetid://' .. id) end)", "the id is given by an event as the game runs"),
        ("print('rbxassetid://' .. box.Text)", "the id is text a player may type"),
        ("local n = 5 print('rbxassetid://' .. n + 100)", "the id is worked out by arithmetic"),
        ("print('rbxassetid://' .. id)", "`id` is not set in this script"),
        ("local id print('rbxassetid://' .. id)", "the id is never given a value"),
        ("local a, b = 1, 2 print('rbxassetid://' .. a .. b)", "the id is put together from several parts"),
        ("print('rbxassetid://' .. player.UserId)", "the id is `UserId` of something only known as the game runs"),
        ("local Ids = { A = 101 } print('rbxassetid://' .. Ids.B)", "the table it is read from has no `B`"),
        ("print('rbxassetid://' .. require(script.Gone).A)", "the module the id comes from was not found"),
        ("print('rbxassetid://' .. http:JSONDecode(x).Id)", "the id comes from the web"),
        ("print('rbxassetid://' .. pick())", "the id is a result of `pick`, which is only known as the game runs"),
        ("for i = 1, 5 do print('rbxassetid://' .. i) end", "the id is a place in a list or a count"),
        ("local Prefix = 'rbxassetid://' print(join(Prefix, 5))", "what this is joined with could not be followed"),
        ("print('rbxthumb://type=GamePass&w=150&h=150&id=' .. 101)", "it makes a thumbnail: give its picture as rbxthumb/GamePass-<id>.png in the assets folder"),
    ]
    .into_iter()
    .enumerate()
    {
        let report = one_script(&format!("why-{n}"), source);
        assert_eq!(ids(&report), "", "{source}\n{report}");
        let line = source.lines().position(|line| line.contains("rbx")).unwrap() + 1;
        assert_eq!(
            report.made.iter().map(ToString::to_string).collect::<Vec<_>>(),
            [format!("Workspace.Main:{line}: {why}")],
            "{source}"
        );
        assert!(report.to_string().contains("extra-ids = [123]"), "{report}");
    }

    // Some of the ids are found, and the rest is still said.
    let source = "local Ids = { A = 101 }\nlocal function play(id) print('rbxassetid://' .. id) end\nplay(Ids.A) play(store:GetAsync('k'))";
    let report = one_script("why-some", source);
    assert_eq!(ids(&report), "101");
    assert_eq!(
        report.made[0].to_string(),
        "Workspace.Main:2: some of its ids are found; the id comes from a data store"
    );
    // A prefix only looked for joins nothing.
    let source = "if id:find('rbxassetid://') then id = id:gsub('rbxassetid://', '') end";
    assert_eq!(one_script("why-find", source).made, []);
}

#[test]
fn another_variable_or_table_gives_nothing() {
    check(
        "scope",
        &[
            ("local id = 7000001 do local id = 101 print('rbxassetid://' .. id) end", "101"),
            ("local function a(id) print('rbxassetid://' .. id) end local function b(id) end a(101) b(7000001)", "101"),
            ("local id = 101 print('rbxassetid://' .. id) local id = 7000001 print(id)", "101"),
            ("for _, id in { 101 } do print('rbxassetid://' .. id) end for _, id in { 7000001 } do print(id) end", "101"),
            ("local A = { Id = 101 } local B = { Id = 7000001 } print('rbxassetid://' .. A.Id)", "101"),
            // Long numbers with nothing to say they are assets.
            ("local Users = { 7000001 } local Prices = { Sword = 7000002 } local soundId = 7000003\nfor _, id in Users do ban(id) end", ""),
        ],
    );
    // Nor when a join could not be followed, but for those named as assets.
    let source =
        "local Prices = { Sword = 7000001 }\nlocal Users = { SoundFan = { UserId = 7000002 } }\n\
        local Sounds = { Sword = 7000003, Volume = 5, 12 }\nlocal big = 7000004\n\
        print('rbxassetid://' .. choose(Sounds))";
    let report = one_script("scope-near", source);
    assert_eq!(ids(&report), "7000003?", "{report}");
    assert_eq!(
        report.uses[0].to_string(),
        "script Workspace.Main:3 (from table `Sounds`, which may be joined where the id could \
         not be followed)"
    );
    assert_eq!(
        report.refused,
        ["Workspace.Main:3: 12 is too small to be taken as an asset id"]
    );
}

#[test]
fn a_find_says_its_table_and_its_join() {
    let source = "local Ids = {\n\tSwords = {\n\t\tBig = 101,\n\t},\n}\n\
        local one = 102\nprint('rbxassetid://' .. Ids.Swords[n], 'rbxassetid://' .. one)\n\
        s.SoundId = 7000001";
    let report = one_script("via", source);
    let uses: Vec<_> = report.uses.iter().map(ToString::to_string).collect();
    assert_eq!(
        uses,
        [
            "script Workspace.Main:3 (from table `Ids.Swords`, joined at line 7)",
            "script Workspace.Main:6 (from `one`, joined at line 7)",
            "script Workspace.Main:8",
        ]
    );
}

#[test]
fn what_says_most_of_an_id_is_kept() {
    // Possible by one use and sure by another; of two kinds; and written two ways.
    let source = "local Ids = { A = 7000001, B = 7000002, C = 7000003 }\n\
        s.SoundId = Ids.A print('rbxassetid://' .. Ids.A)\n\
        s.SoundId = 'rbxassetid://' .. Ids.B d.Image = 'rbxassetid://' .. Ids.B\n\
        print('rbxassetid://' .. Ids.C, 'http://www.roblox.com/asset/?id=' .. Ids.C)";
    let report = one_script("most", source);
    let uses: Vec<_> = report
        .uses
        .iter()
        .map(|used| (used.reference.as_str(), used.kind, used.possible))
        .collect();
    assert_eq!(
        uses,
        [
            ("rbxassetid://7000001", Some(AssetKind::Sound), false),
            ("rbxassetid://7000002", Some(AssetKind::Sound), false),
            ("rbxassetid://7000002", Some(AssetKind::Image), false),
            ("rbxassetid://7000003", None, false),
            ("http://www.roblox.com/asset/?id=7000003", None, false),
        ]
    );
}

#[test]
fn numbers_that_cannot_be_ids_are_refused_with_why() {
    let source = "local Ids = { 101, 0, 102, 103, 104 }\n\
        for _, id in Ids do print('rbxassetid://' .. id) end\n\
        print('rbxassetid://' .. -5, 'rbxassetid://' .. 1.5, 'rbxassetid://' .. 1e20)\n\
        print('rbxassetid://' .. 999999999999999, 'rbxassetid://' .. 1000000000000000)\n\
        s.SoundId = 999999 t.SoundId = 1000000";
    let report = one_script("refused", source);
    // One value in five that is none does not make the table doubted.
    assert_eq!(
        ids(&report),
        "101 102 103 104 999999999999999 1000000?",
        "{report}"
    );
    let expected = [
        "1: 0 is never an asset id",
        "3: -5 is below 0, and an asset id is not",
        "3: 1.5 is not a whole number written in digits alone",
        "3: 1e20 is out of range: an asset id has at most 15 digits",
        "4: 1000000000000000 is out of range: an asset id has at most 15 digits",
        "5: 999999 is too small to be taken as an asset id",
    ];
    assert_eq!(
        report.refused,
        expected.map(|text| format!("Workspace.Main:{text}"))
    );
    assert!(report
        .to_string()
        .contains("not taken as an asset id: Workspace.Main:1: 0 is never an asset id\n"));
}

#[test]
fn a_table_with_many_values_that_are_no_ids_is_doubted() {
    let joined = "for _, id in Ids do print('rbxassetid://' .. id) end";
    // Two of five: the rest are only possible, and a short one is refused.
    let source = format!("local Ids = {{ 7000001, 7000002, 7000003, -1, 12 }}\n{joined}");
    let report = one_script("doubted", &source);
    assert_eq!(ids(&report), "7000001? 7000002? 7000003?", "{report}");
    assert_eq!(
        report.uses[0].to_string(),
        "script Workspace.Main:1 (from table `Ids`, joined at line 2; 2 of the 5 values it \
         gives there are no asset ids)"
    );
    assert_eq!(report.refused.len(), 2);
    // One of four is not enough, and leaves the short one an id as well.
    let source = format!("local Ids = {{ 7000001, 7000002, 7000003, 12 }}\n{joined}");
    assert_eq!(
        ids(&one_script("not-doubted", &source)),
        "7000001 7000002 7000003 12"
    );
    // Records are judged by what is read from them, over the whole list.
    let source = "local L = { { Id = 7000001, P = 1 }, { Id = 0, P = 2 } }\nfor _, l in L do print('rbxassetid://' .. l.Id) end";
    assert_eq!(ids(&one_script("doubted-records", source)), "7000001?");
    // Which value is read is not known, and the table holds other things too.
    let source =
        "local C = { Name = 'x', Id = 7000001, Speed = 16 }\nprint('rbxassetid://' .. C[key])";
    let report = one_script("doubted-mixed", source);
    assert_eq!(ids(&report), "7000001?", "{report}");
    assert_eq!(
        report.refused,
        ["Workspace.Main:1: 16 is too small to be taken as an asset id"]
    );
}

#[test]
fn a_large_script_is_scanned_fast() {
    let mut source = "local Ids = {\n".to_owned();
    for n in 0..2000 {
        let _ = writeln!(source, "\tItem{n} = {},", 7_000_000 + n);
    }
    source.push_str("}\n");
    for n in 0..2000 {
        let _ = write!(
            source,
            "local function play{n}(name, id)\n\tlocal key = `Item{{name}}`\n\
             \tsound.SoundId = 'rbxassetid://' .. (Ids[key] or id)\nend\nplay{n}('a', Ids.Item{n})\n"
        );
        if n % 100 == 99 {
            // A script has at most 200 local variables at once.
            source.push_str("do local x = 1 end\n");
        }
    }
    assert!(source.lines().count() > 10_000);
    let started = std::time::Instant::now();
    let report = one_script("large", &source);
    let took = started.elapsed();
    println!("scanned in {took:?}");
    assert_eq!(report.uses.len(), 2000);
    // Unoptimised, on a machine running every other test too.
    assert!(took.as_secs() < 10, "{took:?}");
}

#[test]
fn a_long_way_to_an_id_is_given_up_and_not_run_out_of_stack() {
    let mut source = "local function f0(id) return ({ a = id }).a or f1(id) end\n".to_owned();
    let mut kinds = "local v0 = 'rbxassetid://' .. f499(101)\n".to_owned();
    for n in 1..500 {
        let _ = writeln!(source, "function f{n}(id) return f{}(id) end", n - 1);
        let _ = writeln!(kinds, "local v{n} = v{}", n - 1);
    }
    source.push_str(&kinds);
    // A program's main thread has as little on Windows.
    let thread = std::thread::Builder::new().stack_size(1 << 20);
    let read = move || one_script("deep", &source).made[0].why.clone();
    let why = thread.spawn(read).unwrap().join().unwrap();
    assert_eq!(why, "the id goes through more steps than are followed");
}

#[test]
fn many_joins_over_one_large_table_are_scanned_fast() {
    let mut source = "local Ids = {\n".to_owned();
    for n in 0..2000 {
        let _ = writeln!(source, "\tItem{n} = {},", 7_000_000 + n);
    }
    source.push_str("}\n");
    for _ in 0..300 {
        source.push_str("sound.SoundId = 'rbxassetid://' .. Ids[key]\nx.Image = Ids[key]\n");
    }
    let started = std::time::Instant::now();
    let report = one_script("many", &source);
    let took = started.elapsed();
    println!("scanned in {took:?}");
    assert_eq!(report.uses.len(), 4000);
    assert!(took.as_secs() < 20, "{took:?}");
}
