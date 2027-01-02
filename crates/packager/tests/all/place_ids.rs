//! Which id each place of a game has, worked out from the scripts of places built in
//! code. Every id is made up.

use crate::common;

use std::path::PathBuf;

use common::tree::{item, place_text, script, value, with_attribute, Item};
use placewright_packager::place_ids::{self, Confidence, Solution};
use placewright_packager::project::{PlaceEntry, Project, DEFAULT_MAX_PLAYERS, NO_ID};
use placewright_packager::{inspect, PlaceReport};

const LOBBY: u64 = 111_000_111;
const ARENA: u64 = 222_000_222;
const DUNGEON: u64 = 333_000_333;

/// A game of places, each its file's name and what is in it, the first the start place.
struct Game {
    project: Project,
    reports: Vec<PlaceReport>,
}

impl Game {
    fn new(name: &str, places: Vec<(&str, Vec<Item>)>) -> Game {
        let folder = common::folder("place-ids", name);
        let mut project = Project::new(folder.join("placewright.toml"), "Game".to_owned());
        let mut reports = Vec::new();
        for (file, services) in places {
            let file = format!("{file}.rbxlx");
            std::fs::write(folder.join(&file), place_text(&services)).unwrap();
            reports.push(inspect(&folder.join(&file)).unwrap().1);
            project.places.push(PlaceEntry {
                id: NO_ID,
                file: PathBuf::from(file),
                world: None,
                start: project.places.is_empty(),
                max_players: DEFAULT_MAX_PLAYERS,
            });
        }
        Game { project, reports }
    }

    fn solve(&self) -> Solution {
        place_ids::of_project(&self.project, &self.reports, &[])
    }

    fn ids(&self) -> Vec<Option<(u64, Confidence)>> {
        self.solve().places.iter().map(|place| place.id).collect()
    }
}

/// A place whose one script is this.
fn main(source: &str) -> Vec<Item> {
    let source = format!("local TeleportService = game:GetService(\"TeleportService\")\n{source}");
    let main = script("Script", "Main", &source);
    vec![item(
        "ServerScriptService",
        "ServerScriptService",
        vec![main],
    )]
}

/// The same with a module every place has, `Ids`.
fn with_ids(ids: &str, source: &str) -> Vec<Item> {
    let mut services = main(&format!(
        "local Ids = require(game.ReplicatedStorage.Ids)\n{source}"
    ));
    let ids = script("ModuleScript", "Ids", ids);
    services.push(item("ReplicatedStorage", "ReplicatedStorage", vec![ids]));
    services
}

/// What a lone script says: each id with whether it alone is meant, then why some
/// teleport cannot be told.
fn said(test: &str, source: &str) -> String {
    said_in(test, main(source))
}

fn said_in(test: &str, services: Vec<Item>) -> String {
    let path = common::folder("place-ids", test).join("Said.rbxlx");
    std::fs::write(&path, place_text(&services)).unwrap();
    let found = inspect(&path).unwrap().1.place_ids;
    let mut said: Vec<String> = found
        .uses
        .iter()
        .map(|used| {
            let several = if used.exact { "" } else { "?" };
            format!("{:?} {}{several}", used.how, used.id)
        })
        .collect();
    said.extend(found.untold.iter().map(ToString::to_string));
    said.join("\n")
}

use Confidence::{Any, Guess, Likely, Sure};

#[test]
fn every_way_a_teleport_is_written_is_read() {
    for (source, expected) in [
        (
            "TeleportService:Teleport(5, player)",
            "Teleport(\"Teleport\") 5",
        ),
        (
            "TeleportService.TeleportAsync(TeleportService, 5, { player })",
            "Teleport(\"TeleportAsync\") 5",
        ),
        (
            "pcall(TeleportService.TeleportToPlaceInstance, TeleportService, 5, job, player)",
            "Teleport(\"TeleportToPlaceInstance\") 5",
        ),
        (
            "xpcall(TeleportService.TeleportPartyAsync, warn, TeleportService, 5, party)",
            "Teleport(\"TeleportPartyAsync\") 5",
        ),
        (
            "local code = game.TeleportService:ReserveServer(5)\n\
             game.TeleportService:TeleportToPrivateServer(5, code, party)",
            "Teleport(\"ReserveServer\") 5\nTeleport(\"TeleportToPrivateServer\") 5",
        ),
        (
            "local function go(id)\n\
             TeleportService:TeleportToSpawnByName(id, \"Gate\", player)\nend\ngo(5) go(6)",
            "Teleport(\"TeleportToSpawnByName\") 5\nTeleport(\"TeleportToSpawnByName\") 6",
        ),
        (
            "local ids = { A = 5, B = 6 }\nTeleportService:ReserveServerAsync(ids[name])",
            "Teleport(\"ReserveServerAsync\") 5?\nTeleport(\"ReserveServerAsync\") 6?",
        ),
        // To the place itself: nothing to find, and nothing missing.
        ("TeleportService:Teleport(game.PlaceId, player)", ""),
        // Another thing's own `Teleport`.
        (
            "local Pads = { }\nfunction Pads:Teleport(n) end\nPads:Teleport(5)",
            "",
        ),
        ("character:Teleport(5)", ""),
        (
            "if game.PlaceId == 5 then end\nif 6 ~= game.PlaceId then return end\n\
             local here = game.PlaceId\nif here == 7 or here > 8 then end",
            "Compared 5\nCompared 6\nCompared 7",
        ),
        (
            "local Names = { [5] = \"Lobby\", [6] = \"Arena\" }\nprint(Names[game.PlaceId])",
            "Listed 5?\nListed 6?",
        ),
        ("if table.find({ 5 }, game.PlaceId) then end", "Compared 5"),
        (
            "local ARENA_PLACE_ID = 7000001\nlocal Price = 7000002",
            "Named 7000001?",
        ),
    ] {
        assert_eq!(said("written", source), expected, "for:\n{source}");
    }
}

#[test]
fn ids_kept_by_objects_are_read() {
    let mut services = main(
        "TeleportService:Teleport(game.ReplicatedStorage.Arena.Value, player)\n\
         TeleportService:Teleport(workspace.Gate:GetAttribute(\"Goes\"), player)",
    );
    let arena = value("IntValue", "Arena", "5");
    services.push(item("ReplicatedStorage", "ReplicatedStorage", vec![arena]));
    let gate = with_attribute(item("Part", "Gate", Vec::new()), "Goes", Some(6.0), "");
    services.push(item("Workspace", "Workspace", vec![gate]));
    assert_eq!(
        said_in("objects", services),
        "Teleport(\"Teleport\") 5\nTeleport(\"Teleport\") 6"
    );
}

#[test]
fn a_teleport_whose_id_is_made_as_the_game_runs_is_told_with_why() {
    for (source, expected) in [
        (
            "TeleportService:Teleport(store:GetAsync(\"last\"), player)",
            "ServerScriptService.Main:2: Teleport: the id comes from a data store",
        ),
        (
            "TeleportService:Teleport(base + 1, player)",
            "ServerScriptService.Main:2: Teleport: the id is worked out by arithmetic",
        ),
        (
            "local id = 5\nif late then id = store:GetAsync(\"last\") end\n\
             TeleportService:TeleportAsync(id, players)",
            "Teleport(\"TeleportAsync\") 5\nServerScriptService.Main:4: TeleportAsync: some of \
             its ids are found; the id comes from a data store",
        ),
        (
            "TeleportService:Teleport(0, player)",
            "ServerScriptService.Main:2: Teleport: `0` is no id: a place's id is a whole number \
             from 1 to 9007199254740991",
        ),
    ] {
        assert_eq!(said("made", source), expected, "for:\n{source}");
    }
}

#[test]
fn of_two_places_each_is_the_one_the_other_teleports_to() {
    let game = Game::new(
        "two",
        vec![
            (
                "One",
                main(&format!("TeleportService:Teleport({ARENA}, p)")),
            ),
            (
                "Two",
                main(&format!("TeleportService:Teleport({LOBBY}, p)")),
            ),
        ],
    );
    assert_eq!(game.ids(), [Some((LOBBY, Likely)), Some((ARENA, Likely))]);
    let solution = game.solve();
    assert!(solution.left_over.is_empty());
    assert_eq!(
        solution.places[0].why,
        "the other place teleports to it (ServerScriptService.Main:2)"
    );
}

#[test]
fn a_place_nothing_names_may_have_any_number() {
    let game = Game::new(
        "one-way",
        vec![
            (
                "One",
                main(&format!("TeleportService:Teleport({ARENA}, p)")),
            ),
            ("Two", main("print(1)")),
        ],
    );
    assert_eq!(game.ids(), [Some((1, Any)), Some((ARENA, Likely))]);
}

#[test]
fn three_places_are_told_by_the_names_beside_their_ids() {
    let ids = format!(
        "return {{ Lobby = {LOBBY}, Places = {{ {{ Name = \"The Arena\", Id = {ARENA} }} }}, \
         DUNGEON_PLACE_ID = {DUNGEON} }}"
    );
    let place = |source| with_ids(&ids, source);
    let game = Game::new(
        "three",
        vec![
            (
                "Quest Lobby",
                place(
                    "TeleportService:Teleport(Ids.Places[1].Id, p)\n\
                     TeleportService:Teleport(Ids.DUNGEON_PLACE_ID, p)",
                ),
            ),
            (
                "Quest Dungeon",
                place("TeleportService:Teleport(Ids.Lobby, p)"),
            ),
            (
                "Quest Arena",
                place("TeleportService:Teleport(Ids.Lobby, p) --"),
            ),
        ],
    );
    assert_eq!(
        game.ids(),
        [
            Some((LOBBY, Likely)),
            Some((DUNGEON, Likely)),
            Some((ARENA, Likely))
        ]
    );
    assert_eq!(
        game.solve().places[1].why,
        "the scripts call it `DUNGEON_PLACE_ID`, as the file is called"
    );
}

/// A place as roblox-ts writes one: ids in a shared module, reached by `TS.import`, and
/// services from a package.
fn roblox_ts(source: &str) -> Vec<Item> {
    let import = "TS.import(script, game:GetService(\"ReplicatedStorage\")";
    let source = format!(
        "local TS = require(game:GetService(\"ReplicatedStorage\"):WaitForChild(\"rbxts_include\")\
         :WaitForChild(\"RuntimeLib\"))\n\
         local _services = {import}, \"rbxts_include\", \"node_modules\", \"@rbxts\", \"services\")\n\
         local TeleportService = _services.TeleportService\n\
         local PLACES_CONFIG = {import}, \"Common\", \"game-config\").PLACES_CONFIG\n{source}"
    );
    let config = format!(
        "local GAME_CONFIG = {{\n\tname = \"Quest\",\n}}\n\
         local PLACES_CONFIG = {{\n\texperienceId = {DUNGEON},\n\tlobbyPlaceId = {LOBBY},\n\
         \tgamePlaceId = {ARENA},\n}}\n\
         return {{\n\tGAME_CONFIG = GAME_CONFIG,\n\tPLACES_CONFIG = PLACES_CONFIG,\n}}"
    );
    let runtime = "local TS = {}\n\
                   function TS.import(context, module, ...)\n\
                   \tfor i = 1, select(\"#\", ...) do\n\
                   \t\tmodule = module:WaitForChild((select(i, ...)))\n\tend\n\
                   \treturn require(module)\nend\nreturn TS";
    let services = "return setmetatable({}, { __index = function(self, name)\n\
                    \treturn game:GetService(name)\nend })";
    let services = script("ModuleScript", "services", services);
    let scope = item("Folder", "@rbxts", vec![services]);
    let include = vec![
        script("ModuleScript", "RuntimeLib", runtime),
        item("Folder", "node_modules", vec![scope]),
    ];
    let common = vec![script("ModuleScript", "game-config", &config)];
    vec![
        item(
            "ServerScriptService",
            "ServerScriptService",
            vec![script("Script", "Main", &source)],
        ),
        item(
            "ReplicatedStorage",
            "ReplicatedStorage",
            vec![
                item("Folder", "rbxts_include", include),
                item("Folder", "Common", common),
            ],
        ),
    ]
}

#[test]
fn the_places_of_a_roblox_ts_game_are_told() {
    let game = Game::new(
        "roblox-ts",
        vec![
            (
                "lobby",
                roblox_ts(
                    "local code = TeleportService:ReserveServer(PLACES_CONFIG.gamePlaceId)\n\
                     TeleportService:TeleportAsync(PLACES_CONFIG.gamePlaceId, { player }, options)",
                ),
            ),
            (
                "game",
                roblox_ts("TeleportService:TeleportAsync(PLACES_CONFIG.lobbyPlaceId, { player })"),
            ),
        ],
    );
    assert_eq!(game.ids(), [Some((LOBBY, Likely)), Some((ARENA, Likely))]);
    assert_eq!(game.solve().left_over, []);
    let text = place_ids::report(&game.project, &game.reports);
    assert!(!text.contains("cannot be told"), "{text}");
    assert!(!text.contains("no place has the id"), "{text}");
}

#[test]
fn a_file_of_plain_words_is_matched_by_an_ids_own_name() {
    let places = |test: &str, ids: String| {
        let place = || with_ids(&ids, "print(1)");
        Game::new(
            test,
            vec![("Lobby", place()), ("game", place()), ("Third", place())],
        )
    };
    for (n, name) in ["gamePlaceId", "GAME_PLACE_ID"].into_iter().enumerate() {
        let ids = format!("return {{ {name} = {ARENA}, OTHER_PLACE = {DUNGEON} }}");
        let game = places(&format!("plain-{n}"), ids);
        assert_eq!(game.ids()[1], Some((ARENA, Likely)), "{name}");
        assert_eq!(
            game.solve().places[1].why,
            format!("the scripts call it `{name}`, as the file is called")
        );
    }
    // The word is in the name of what holds the id, or beside other plain ones.
    for (n, ids) in [
        format!("return {{ Game = {{ PlaceId = {ARENA}, OTHER_PLACE = {DUNGEON} }} }}"),
        format!("return {{ GameConfigPlace = {ARENA}, OTHER_PLACE = {DUNGEON} }}"),
        format!("return {{ GameConfig = {{ PlaceId = {ARENA}, OTHER_PLACE = {DUNGEON} }} }}"),
    ]
    .into_iter()
    .enumerate()
    {
        let game = places(&format!("not-plain-{n}"), ids.clone());
        assert_eq!(game.ids()[1], None, "{ids}");
    }
}

#[test]
fn an_id_named_for_something_else_is_no_places() {
    for name in [
        "experienceId",
        "universeId",
        "UNIVERSE_ID",
        "gameId",
        "GameId",
        "VIP_BADGE_ID",
        "groupId",
        "gamePassId",
    ] {
        let source = format!("local PLACES = {{ {name} = 7000001, Arena = 7000002 }}");
        assert_eq!(said("other", &source), "Named 7000002?", "{name}");
        // Nor when any of the table may be meant.
        let source = format!("{source}\nTeleportService:Teleport(PLACES[key], player)");
        let expected = "Teleport(\"Teleport\") 7000002";
        assert_eq!(said("other-any", &source), expected, "{name}");
    }
    // These are places all the same.
    for name in [
        "experiencePlaceId",
        "UserLobby",
        "TeamGame",
        "LOBBY_GAME_ID",
    ] {
        let source = format!("local PLACES = {{ {name} = 7000001 }}");
        assert_eq!(said("still", &source), "Named 7000001?", "{name}");
    }
    // What a teleport is given itself is a place's, whatever it is called.
    assert_eq!(
        said(
            "given",
            "local gameId = 7000001\nTeleportService:Teleport(gameId, player)"
        ),
        "Teleport(\"Teleport\") 7000001"
    );
}

#[test]
fn a_table_every_place_has_leaves_the_last_id_to_the_last_place() {
    let ids = format!("return {{ Lobby = {LOBBY}, Arena = {ARENA}, Extra = {DUNGEON} }}");
    // The very same scripts are in every place, so no teleport says where it is from.
    let place = || with_ids(&ids, "TeleportService:Teleport(Ids[name], p)");
    let game = Game::new(
        "table",
        vec![("Lobby", place()), ("Arena", place()), ("Third", place())],
    );
    assert_eq!(
        game.ids(),
        [
            Some((LOBBY, Likely)),
            Some((ARENA, Likely)),
            Some((DUNGEON, Likely))
        ]
    );
    assert_eq!(
        game.solve().places[2].why,
        "it is the only id left of a table of ids every place has"
    );
}

#[test]
fn an_id_nothing_teleports_to_is_probably_the_start_place() {
    let source = format!(
        "local Names = {{ [{LOBBY}] = \"x1\", [{ARENA}] = \"x2\", [{DUNGEON}] = \"x3\" }}\n\
         print(Names[game.PlaceId])"
    );
    let shared = || script("ModuleScript", "Names", &source);
    let place = |source: String| {
        let mut services = main(&source);
        services[0].children.push(shared());
        services
    };
    let to = |id: u64| format!("TeleportService:Teleport({id}, p)");
    let game = Game::new(
        "start",
        vec![
            ("P", place(format!("{}\n{}", to(ARENA), to(DUNGEON)))),
            ("Q", place(to(ARENA))),
            ("R", place(to(DUNGEON))),
        ],
    );
    let ids = game.ids();
    assert_eq!(ids[0].unwrap().0, LOBBY);
    let mut all: Vec<u64> = ids.iter().map(|id| id.unwrap().0).collect();
    assert_eq!(all, [LOBBY, DUNGEON, ARENA]);
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), 3);
}

#[test]
fn a_comparison_beats_the_name_and_the_other_places_teleport() {
    let game = Game::new(
        "compared",
        vec![
            (
                "Lobby",
                main(&format!(
                    "local LOBBY_ID = {ARENA}\nTeleportService:Teleport({DUNGEON}, p)"
                )),
            ),
            (
                "Arena",
                main(&format!(
                    "assert(game.PlaceId == {LOBBY})\nlocal ARENA_ID = {ARENA}\n\
                     TeleportService:Teleport(ARENA_ID, p)"
                )),
            ),
        ],
    );
    let solution = game.solve();
    assert_eq!(solution.places[1].id, Some((LOBBY, Sure)));
    assert_eq!(
        solution.places[1].why,
        "a script only this place has compares game.PlaceId with it (ServerScriptService.Main:2)"
    );
    // The name beside it is more like the other file, and it says it is less sure.
    assert_eq!(solution.places[0].id, Some((ARENA, Guess)));
    let left: Vec<u64> = solution.left_over.iter().map(|left| left.id).collect();
    assert_eq!(left, [DUNGEON]);
}

#[test]
fn a_comparison_in_a_script_every_place_has_says_nothing_alone() {
    let source = format!("if game.PlaceId == {LOBBY} then print(1) end");
    let game = Game::new(
        "shared-comparison",
        vec![("A", main(&source)), ("B", main(&source))],
    );
    assert_eq!(game.ids(), [None, None]);
    assert_eq!(game.solve().left_over.len(), 1);
}

#[test]
fn two_places_that_compare_with_one_id_are_told_as_a_conflict() {
    let game = Game::new(
        "conflict",
        vec![
            ("A", main(&format!("print(game.PlaceId == {LOBBY})"))),
            ("B", main(&format!("assert(game.PlaceId == {LOBBY})"))),
        ],
    );
    let solution = game.solve();
    assert_eq!(game.ids(), [None, None]);
    assert_eq!(solution.conflicts.len(), 1);
    assert!(solution.conflicts[0].starts_with("A and B each compare game.PlaceId"));
}

#[test]
fn what_cannot_be_told_is_left_and_asked_for() {
    let source = "TeleportService:Teleport(store:GetAsync(\"next\"), p)";
    let game = Game::new(
        "unsolvable",
        vec![("A", main(source)), ("B", main("print(1)"))],
    );
    let solution = game.solve();
    assert_eq!(game.ids(), [None, None]);
    assert!(solution.places[0].why.contains("made as they run"));
    let text = place_ids::report(&game.project, &game.reports);
    assert!(
        text.contains("warning: A.rbxlx: no id yet; no id"),
        "{text}"
    );
    assert!(
        text.contains("cannot be told: A: ServerScriptService.Main:2: Teleport: the id comes from"),
        "{text}"
    );
}

#[test]
fn an_id_the_developer_gave_is_kept_and_leaves_the_others_theirs() {
    let to = |id: u64| main(&format!("TeleportService:Teleport({id}, p)"));
    let game = Game::new("settled", vec![("One", to(ARENA)), ("Two", to(LOBBY))]);
    let given = [Some(ARENA), None];
    let solution = place_ids::of_project(&game.project, &game.reports, &given);
    assert_eq!(solution.places[0].id, Some((ARENA, Sure)));
    assert_ne!(solution.places[1].id.map(|(id, _)| id), Some(ARENA));
}

#[test]
fn check_sets_the_projects_ids_beside_what_the_scripts_say() {
    let mut game = Game::new(
        "report",
        vec![
            (
                "One",
                main(&format!(
                    "TeleportService:Teleport({ARENA}, p)\nlocal SECRET_PLACE = {DUNGEON}"
                )),
            ),
            (
                "Two",
                main(&format!("TeleportService:Teleport({LOBBY}, p)")),
            ),
        ],
    );
    game.project.places[0].id = LOBBY;
    game.project.places[1].id = 7;
    let text = place_ids::report(&game.project, &game.reports);
    for line in [
        format!("  One.rbxlx: id {LOBBY}; the scripts say the same (likely): the other place"),
        format!("  warning: Two.rbxlx: id 7; the scripts say {ARENA} (likely): the other place"),
        format!(
            "  warning: no place has the id {DUNGEON} `SECRET_PLACE` (One: \
             ServerScriptService.Main:3)"
        ),
    ] {
        assert!(text.contains(&line), "no `{line}` in:\n{text}");
    }
}

#[test]
fn a_game_of_one_place_needs_no_ids() {
    let source = format!("TeleportService:Teleport({ARENA}, p)");
    let game = Game::new("one", vec![("Only", main(&source))]);
    assert_eq!(game.ids(), [Some((1, Any))]);
    let text = place_ids::report(&game.project, &game.reports);
    assert!(
        text.starts_with("place ids: none needed. The game has one place"),
        "{text}"
    );
    assert!(
        text.contains(&format!("{ARENA} (ServerScriptService.Main:2)")),
        "{text}"
    );
    assert!(!text.contains("warning"), "{text}");
    let quiet = Game::new("one-quiet", vec![("Only", main("print(1)"))]);
    assert_eq!(place_ids::report(&quiet.project, &quiet.reports), "");
}

#[test]
fn an_id_is_as_large_as_a_script_holds_exactly() {
    assert_eq!(place_ids::check_id(" 9007199254740991 "), Ok((1 << 53) - 1));
    for wrong in ["", "0", "-1", "+5", "1.5", "9007199254740992", "five"] {
        assert!(place_ids::check_id(wrong).is_err(), "{wrong:?}");
    }
}
