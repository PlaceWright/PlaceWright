//! `TeleportService` as a server's and a client's scripts use it, with the test as the
//! host that puts what they ask to a coordinator.

mod support;

use placewright_core::{InstanceId, Value};
use placewright_roles::{
    Destination, GameId, PlaceId, Refused, Reservation, ServerReply, TeleportError, Teleported,
    UserId,
};
use placewright_script::{Here, OutputLevel, TeleportAsk, TeleportNews, User};
use support::World;

fn user(name: &str, user_id: i64) -> User {
    User {
        name: name.to_owned(),
        display_name: name.to_owned(),
        user_id,
    }
}

/// A server with two players in it, Ada and Bo, and `teleports` and `Try` for its scripts.
fn server() -> (World, [InstanceId; 2]) {
    let world = World::real();
    world.run("game:GetService('Players').CharacterAutoLoads = false");
    world.runtime.set_here(&Here {
        job: "job-1".to_owned(),
        game: GameId(5),
        place: PlaceId(101),
        private_server: String::new(),
    });
    let players = [("Ada", 1), ("Bo", 2)]
        .map(|(name, id)| world.runtime.add_player(&user(name, id)).unwrap());
    (world, players)
}

/// Prints every failure and every state of Ada's.
const HEAR: &str = r#"
    game:GetService("TeleportService").TeleportInitFailed:Connect(
        function(player, result, message, place, options)
            print("failed", player, result.Name, place, options:GetTeleportData())
        end)
    game.Players.Ada.OnTeleport:Connect(function(state, place) print(state.Name, place) end)
"#;

/// The one thing the scripts ask of the coordinator.
#[track_caller]
fn asked(world: &World) -> (u64, TeleportAsk) {
    let mut asks = world.runtime.take_teleport_asks();
    assert_eq!(asks.len(), 1, "{asks:?}, {:?}", world.lines());
    asks.remove(0)
}

fn refusal(why: Refused) -> ServerReply {
    ServerReply::Refused(TeleportError::new(why, "no"))
}

fn went(private_server: &str, access_code: &str) -> ServerReply {
    ServerReply::Teleported(Teleported {
        place: PlaceId(102),
        job: "job-2".to_owned(),
        private_server: private_server.to_owned(),
        access_code: access_code.to_owned(),
        seats: Vec::new(),
    })
}

#[test]
fn the_game_tells_which_server_this_is() {
    let (world, _) = server();
    let printed = world.printed(
        "print(game.JobId, game.GameId, game.PlaceId, game.PrivateServerId == '', \
         game.PrivateServerOwnerId)",
    );
    assert_eq!(printed, ["job-1 5 101 true 0"]);
}

#[test]
fn wrong_arguments_raise() {
    let (world, _) = server();
    world.runtime.carry_teleports();
    let source = r#"
        local teleports = game:GetService("TeleportService")
        local ada = game.Players.Ada
        local many = {}
        for _ = 1, 3 do table.insert(many, workspace) end
        local function try(name, ...)
            local ok, message = pcall(teleports[name], teleports, ...)
            print(ok, (string.gsub(message, "^.-:%d+: ", "")))
        end
        try("TeleportAsync", 102, {})
        try("TeleportAsync", 102, many)
        try("TeleportAsync", 102, { ada }, workspace)
        try("TeleportAsync", -1, { ada })
        try("Teleport", 102)
        local options = Instance.new("TeleportOptions")
        options.ShouldReserveServer = true
        options.ServerInstanceId = "job-9"
        try("TeleportAsync", 102, { ada }, options)
    "#;
    assert_eq!(
        world.printed(source),
        [
            "false Players empty: there is nobody to teleport",
            "false List of players instances is incorrect",
            "false TeleportOptions not of correct type",
            "false Invalid placeId: it is below 0",
            "false Argument 2 missing or nil",
            "false Incompatible Parameters: only one of ReservedServerId, VipServerId, \
             ReservedServerAccessCode, ShouldReserveServer, ServerInstanceId and \
             ForcePublicServer may be set",
        ]
    );
    assert!(world.runtime.take_teleport_asks().is_empty());
}

#[test]
fn a_server_asks_the_coordinator_and_the_script_waits_for_the_answer() {
    let (world, players) = server();
    world.runtime.carry_teleports();
    let source = r#"
        local options = Instance.new("TeleportOptions")
        options.ShouldReserveServer = true
        options:SetTeleportData({ score = 7 })
        local both = game.Players:GetPlayers()
        local result = game:GetService("TeleportService"):TeleportAsync(102, both, options)
        print(result.ClassName, result.PrivateServerId, result.ReservedServerAccessCode)
    "#;
    assert!(world.printed(source).is_empty());
    let (number, ask) = asked(&world);
    let TeleportAsk::Leave(leaving) = ask else {
        panic!("{ask:?}");
    };
    assert_eq!(leaving.place, PlaceId(102));
    assert_eq!(leaving.to, Destination::NewReserved);
    assert_eq!(leaving.players, players);
    assert!(leaving.by_server && leaving.data.is_some());
    world
        .runtime
        .teleport_answered(number, went("private-1", "code-1"));
    world.steps(1);
    assert_eq!(world.lines(), ["TeleportAsyncResult private-1 code-1"]);
}

#[test]
fn a_refused_teleport_is_told_and_can_be_tried_again() {
    let (world, [ada, _]) = server();
    world.runtime.carry_teleports();
    world.run(HEAR);
    let send = r#"
        local teleports = game:GetService("TeleportService")
        teleports:Teleport(102, game.Players.Ada, "mine")
    "#;
    for (why, result) in [
        (Refused::Failure, "Failure"),
        (Refused::NotFound, "GameNotFound"),
        (Refused::Ended, "GameEnded"),
        (Refused::Full, "GameFull"),
        (Refused::Unauthorized, "Unauthorized"),
    ] {
        world.printed(send);
        let (number, _) = asked(&world);
        world.runtime.teleport_answered(number, refusal(why));
        world.steps(1);
        assert_eq!(
            world.lines(),
            [
                "RequestedFromServer 102",
                "Started 102",
                "Failed 102",
                &format!("failed Ada {result} 102 mine"),
            ]
        );
    }
    // The client is told the same.
    let news = world.runtime.take_teleport_news();
    assert!(news.iter().all(|(player, _)| *player == ada));
    let failures = news
        .iter()
        .filter(|(_, news)| matches!(news, TeleportNews::Failed { .. }));
    assert_eq!(failures.count(), 5);
}

#[test]
fn a_player_on_the_way_is_not_teleported_again() {
    let (world, _) = server();
    world.runtime.carry_teleports();
    world.run(HEAR);
    world.printed(
        r#"
        local teleports = game:GetService("TeleportService")
        teleports:Teleport(102, game.Players.Ada, "first")
        teleports:Teleport(103, game.Players.Ada, "second")
    "#,
    );
    world.steps(1);
    let (_, ask) = asked(&world);
    assert!(matches!(ask, TeleportAsk::Leave(leaving) if leaving.place == PlaceId(102)));
    let lines = world.lines();
    assert!(
        lines.contains(&"failed Ada IsTeleporting 103 second".to_owned()),
        "{lines:?}"
    );
}

#[test]
fn a_reserved_server_and_a_players_server_are_asked_for() {
    let (world, _) = server();
    world.runtime.carry_teleports();
    let ask = |source: &str, reply: ServerReply| {
        world.printed(source);
        let (number, ask) = asked(&world);
        world.runtime.teleport_answered(number, reply);
        world.steps(1);
        (ask, world.lines())
    };
    let reserve = "print(game:GetService('TeleportService'):ReserveServerAsync(102))";
    let reserved = ServerReply::Reserved(Reservation {
        access_code: "code".to_owned(),
        private_server: "private".to_owned(),
    });
    let (asked_for, lines) = ask(reserve, reserved);
    let place = PlaceId(102);
    assert_eq!(asked_for, TeleportAsk::Reserve { place });
    assert_eq!(lines, ["code private"]);

    let find = "print(game:GetService('TeleportService'):GetPlayerPlaceInstanceAsync(9))";
    for (job, here) in [("job-1", "true"), ("job-7", "false")] {
        let found = ServerReply::Found {
            place,
            job: job.to_owned(),
        };
        let (asked_for, lines) = ask(find, found);
        assert_eq!(asked_for, TeleportAsk::Find { user: UserId(9) });
        assert_eq!(lines, [format!("{here}  102 {job}")]);
    }

    // What is not told by `TeleportInitFailed` raises.
    let caught = "print(pcall(function() \
                  game:GetService('TeleportService'):ReserveServerAsync(9) end))";
    let (_, lines) = ask(caught, refusal(Refused::NotFound));
    assert_eq!(lines, ["false test:1: no"]);
}

#[test]
fn a_server_with_no_coordinator_fails_each_teleport() {
    let (world, _) = server();
    world.run(HEAR);
    world.clear();
    world.run(
        r#"
        local teleports = game:GetService("TeleportService")
        teleports:TeleportAsync(102, { game.Players.Ada })
        print("went on")
        print((pcall(teleports.ReserveServerAsync, teleports, 102)))
    "#,
    );
    world.steps(1);
    let lines = world.lines();
    for line in ["failed Ada Failure 102 nil", "went on", "false"] {
        assert!(lines.iter().any(|said| said == line), "{line}: {lines:?}");
    }
    assert!(world.runtime.take_teleport_asks().is_empty());
}

#[test]
fn teleport_data_keeps_plain_values_and_says_what_it_leaves_out() {
    let (world, _) = server();
    world.run(
        r#"
        local options = Instance.new("TeleportOptions")
        options:SetTeleportData({ part = workspace, name = "rope", deep = { 1, 2, 3 } })
        local data = options:GetTeleportData()
        print(data.part, data.name, #data.deep)
    "#,
    );
    assert_eq!(world.of(OutputLevel::Print), ["nil rope 3"]);
    let errors = world.errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains("teleport data cannot hold"),
        "{errors:?}"
    );
}

#[test]
fn a_clients_script_teleports_its_own_player_alone() {
    let world = World::real();
    world.run("game:GetService('Players').CharacterAutoLoads = false");
    let ada = world.runtime.add_player(&user("Ada", 1)).unwrap();
    world.runtime.add_player(&user("Bo", 2)).unwrap();
    let players = world.service("Players");
    let own = Value::Instance(Some(ada));
    let mut model = world.model.borrow_mut();
    model.set_unchecked(players, "LocalPlayer", own).unwrap();
    drop(model);
    world.runtime.follow_server();
    world.runtime.carry_teleports();
    let source = r#"
        local teleports = game:GetService("TeleportService")
        teleports:TeleportToPlaceInstance(102, "job-2", nil, "Gate")
        print((pcall(teleports.Teleport, teleports, 102, game.Players.Bo)))
        print((pcall(teleports.TeleportAsync, teleports, 102, { game.Players.Ada })))
        print((pcall(teleports.ReserveServerAsync, teleports, 102)))
        teleports:SetTeleportSetting("volume", 0.5)
        print(teleports:GetTeleportSetting("volume"), teleports:GetTeleportSetting("other"))
        print(teleports:GetLocalPlayerTeleportData(), teleports:GetArrivingTeleportGui())
    "#;
    assert_eq!(
        world.printed(source),
        ["false", "false", "false", "0.5 nil", "nil nil"]
    );
    let wishes = world.runtime.take_teleport_wishes();
    assert_eq!(wishes.len(), 1, "{wishes:?}");
    let wish = &wishes[0];
    assert_eq!((wish.place, wish.job.as_str()), (PlaceId(102), "job-2"));
    assert_eq!(wish.spawn, "Gate");
}

#[test]
fn nobody_is_in_a_party_and_who_was_not_teleported_brings_nothing() {
    let (world, _) = server();
    let source = r#"
        local social = game:GetService("SocialService")
        local ada = game.Players.Ada
        print(ada.PartyId == "", #social:GetPlayersByPartyId("x"))
        local join = ada:GetJoinData()
        print(join.SourcePlaceId, join.TeleportData, join.Members, join.LaunchData == "")
    "#;
    assert_eq!(world.printed(source), ["true 0", "nil nil nil true"]);
    world.clear();
    world.run("print(#game:GetService('SocialService'):GetPartyAsync('x'))");
    world.steps(1);
    assert_eq!(world.lines(), ["0"]);
}
