//! The default list of players: names, stats, teams, and what shows and hides it.

mod support;

use placewright_core::input::Devices;
use placewright_core::InstanceId;
use placewright_script::{ExitReason, InputEvent, Key, MouseButton, User};
use support::World;

/// `stat(player, name, value, class)` gives a player a stat, and `lines()` prints the list
/// as it is read from the top: each line's texts, and in brackets one that heads a team.
const PRELUDE: &str = r#"
local Players, Teams = game:GetService("Players"), game:GetService("Teams")
local function stat(player, name, value, class)
    local holder = player:FindFirstChild("leaderstats")
    if not holder then
        holder = Instance.new("Folder")
        holder.Parent = player
        holder.Name = "leaderstats"
    end
    local made = Instance.new(class or "IntValue")
    made.Name, made.Value = name, value
    made.Parent = holder
    return made
end
local function lines()
    local gui = Players.LocalPlayer.PlayerGui.DefaultPlayerList
    local function texts(line)
        local all = {}
        for _, label in line:GetChildren() do
            if label:IsA("TextLabel") and label.Text ~= "" then table.insert(all, label.Text) end
        end
        return table.concat(all, " ")
    end
    if gui.Back.Stats.Visible then print(texts(gui.Back.Stats)) end
    local rows = gui.Back.List:GetChildren()
    table.sort(rows, function(a, b) return a.Position.Y.Offset < b.Position.Y.Offset end)
    for _, row in rows do
        print(if row.Name == "Team" then `[{texts(row)}]` else texts(row))
    end
end
"#;

fn join(world: &World, id: i64, name: &str) -> InstanceId {
    let user = User {
        name: name.to_owned(),
        display_name: format!("{name}y"),
        user_id: id,
    };
    world.runtime.add_player(&user).unwrap()
}

fn eval(world: &World, source: &str) -> Vec<String> {
    let printed = world.eval(&format!("{PRELUDE}{source}"));
    world.frames(12);
    printed
}

fn lines(world: &World) -> Vec<String> {
    eval(world, "lines()")
}

fn shows(world: &World) -> bool {
    world.frames(2);
    let on = world.eval("print(game.Players.LocalPlayer.PlayerGui.DefaultPlayerList.Enabled)");
    on == ["true"]
}

#[test]
fn it_names_who_is_here_and_sorts_them_by_the_first_stat() {
    let world = World::new();
    let ann = join(&world, 2, "Ann");
    join(&world, 3, "Bob");
    world.frames(12);
    assert_eq!(lines(&world), ["Player", "Anny", "Boby"]);

    eval(
        &world,
        r#"
        stat(Players.Player, "Gold", 5)
        stat(Players.Player, "Rank", "Pawn", "StringValue")
        stat(Players.Ann, "Gold", 1234567)
        stat(Players.Ann, "Rank", "King", "StringValue")
        stat(Players.Bob, "Gold", 12345.5, "NumberValue")
        "#,
    );
    let sorted = [
        "People Gold Rank",
        "Anny 1.2M King",
        "Boby 12.3K -",
        "Player 5 Pawn",
    ];
    assert_eq!(lines(&world), sorted);

    // It follows a value, a name and who leaves.
    eval(
        &world,
        "Players.Player.leaderstats.Gold.Value = 2000000000\nPlayers.Bob.DisplayName = 'Rob'",
    );
    world.runtime.remove_player(ann, ExitReason::Unknown);
    world.frames(12);
    assert_eq!(
        lines(&world),
        ["People Gold Rank", "Player 2B Pawn", "Rob 12.3K -"]
    );
}

#[test]
fn a_long_number_is_cut_short() {
    let world = World::new();
    world.frames(12);
    eval(&world, "stat(Players.Player, 'N', 0, 'NumberValue')");
    // As Studio shows them.
    for (value, text) in [
        ("1250", "1,250"),
        ("123456", "123,456"),
        ("-1500", "-1,500"),
        ("-123456", "-123K"),
        ("1234567", "1.2M"),
        ("12345678", "12.3M"),
        ("-9876543210", "-9.8B"),
        ("1.5e12", "1,500B"),
        ("1e15", "1,000,000B"),
        ("0.004", "0.004"),
        ("5.6789", "5.6789"),
        ("100.26", "100.26"),
        ("12.3456", "12.3"),
        ("0.123456", "0.1"),
        ("0.00012345", "0"),
        ("999.999", "999"),
        ("1234.56", "1.2K"),
        ("999999.9", "999K"),
    ] {
        eval(
            &world,
            &format!("Players.Player.leaderstats.N.Value = {value}"),
        );
        assert_eq!(lines(&world)[1], format!("Player {text}"), "{value}");
    }
}

#[test]
fn a_primary_stat_comes_first_and_then_the_higher_priority() {
    let world = World::new();
    join(&world, 2, "Ann");
    eval(
        &world,
        r#"
        for index, player in { Players.Player, Players.Ann } do
            for at, name in { "A", "B", "C", "D", "E" } do
                stat(player, name, at * 10 + index)
            end
        end
        local function mark(name, class, value)
            local made = Instance.new(class)
            made.Name = name
            made.Value = value
            return made
        end
        mark("Priority", "NumberValue", 2).Parent = Players.Player.leaderstats.C
        mark("Priority", "NumberValue", 1).Parent = Players.Player.leaderstats.B
        mark("IsPrimary", "BoolValue", true).Parent = Players.Player.leaderstats.D
        "#,
    );
    // Four at most; the first says the order.
    assert_eq!(
        lines(&world),
        ["People D C B A", "Anny 42 32 22 12", "Player 41 31 21 11"]
    );
    eval(
        &world,
        "Players.Player.leaderstats.D.IsPrimary.Value = false",
    );
    assert_eq!(lines(&world)[0], "People C B A D");
}

#[test]
fn teams_head_their_players_with_their_colour() {
    let world = World::new();
    world.eval(
        r#"
        for _, name in { "Red", "Blue" } do
            local team = Instance.new("Team")
            team.Name, team.TeamColor = name, BrickColor.new("Bright " .. string.lower(name))
            team.AutoAssignable = false
            team.Parent = game:GetService("Teams")
        end
        "#,
    );
    for (id, name) in [(2, "Ann"), (3, "Bob"), (4, "Cat")] {
        join(&world, id, name);
    }
    eval(
        &world,
        r#"
        for at, player in Players:GetPlayers() do stat(player, "Points", at) end
        Players.Player.Team = Teams.Blue
        Players.Ann.Team = Teams.Blue
        Players.Bob.Team = Teams.Red
        "#,
    );
    let grouped = [
        "People Points",
        "[Red -]",
        "Boby 3",
        "[Blue -]",
        "Anny 2",
        "Player 1",
        "[Neutral 4]",
        "Caty 4",
    ];
    assert_eq!(lines(&world), grouped);
    let color = r#"
        for _, row in Players.LocalPlayer.PlayerGui.DefaultPlayerList.Back.List:GetChildren() do
            if row.Name == "Team" and row.Title.Text == "Red" then
                print(row.BackgroundColor3 == Teams.Red.TeamColor.Color)
            end
        end
    "#;
    assert_eq!(eval(&world, color), ["true"]);

    eval(
        &world,
        r#"
        Players.Cat.Team = Teams.Red
        Players.Player.leaderstats.Points.Value = 9
        Teams.Blue.Name = "Sea"
        "#,
    );
    let moved = [
        "People Points",
        "[Red -]",
        "Caty 4",
        "Boby 3",
        "[Sea -]",
        "Player 9",
        "Anny 2",
    ];
    assert_eq!(lines(&world), moved);
    eval(&world, "Teams:ClearAllChildren()");
    assert_eq!(lines(&world).len(), 5, "no team is left to head any");
}

#[test]
fn the_button_in_the_top_bar_opens_a_list_that_was_closed() {
    let world = World::new();
    world.frames(12);
    assert!(shows(&world));
    let at = world.eval(
        "local b = game.Players.LocalPlayer.PlayerGui.DefaultPlayerListButton.Button
         local inset = game:GetService('GuiService'):GetGuiInset()
         print(b.AbsolutePosition.X + b.AbsoluteSize.X / 2 + inset.X)
         print(b.AbsolutePosition.Y + b.AbsoluteSize.Y / 2 + inset.Y)",
    );
    let position = [at[0].parse().unwrap(), at[1].parse().unwrap()];
    let click = || {
        world.push(InputEvent::MouseMove {
            position,
            delta: [0.0; 2],
        });
        world.push(InputEvent::MouseButtonDown(MouseButton::Left));
        world.frames(1);
        world.push(InputEvent::MouseButtonUp(MouseButton::Left));
        shows(&world)
    };
    // It is within the top bar.
    assert!(position[1] < 58.0, "{position:?}");
    assert!(!click());
    assert!(click());
    // Closed by Tab, it is opened by the button all the same.
    world.key(Key::Tab, true);
    world.frames(1);
    world.key(Key::Tab, false);
    assert!(!shows(&world));
    assert!(click());
    // A place that takes the list away takes the button too.
    world.eval(
        "game:GetService('StarterGui'):SetCoreGuiEnabled(Enum.CoreGuiType.PlayerList, false)",
    );
    world.frames(2);
    let on =
        world.eval("print(game.Players.LocalPlayer.PlayerGui.DefaultPlayerListButton.Enabled)");
    assert_eq!(on, ["false"]);
}

#[test]
fn tab_and_the_place_show_and_hide_it() {
    let world = World::new();
    world.frames(12);
    assert!(shows(&world));
    let tab = || {
        world.key(Key::Tab, true);
        world.frames(1);
        world.key(Key::Tab, false);
        shows(&world)
    };
    assert!(!tab());
    assert!(tab());

    let on = |on: bool| {
        world.eval(&format!(
            "local gui = game:GetService('StarterGui')
             gui:SetCoreGuiEnabled(Enum.CoreGuiType.PlayerList, {on})
             print(gui:GetCoreGuiEnabled(Enum.CoreGuiType.PlayerList))"
        ))
    };
    assert_eq!(on(false), ["false"]);
    assert!(!shows(&world));
    // Tab brings back nothing the place took away.
    assert!(!tab());
    // What changed while it was away is there when it is back.
    join(&world, 2, "Ann");
    on(true);
    assert!(shows(&world));
    world.frames(12);
    assert_eq!(lines(&world), ["Player", "Anny"]);
}

#[test]
fn a_script_opens_closes_and_takes_it_away_by_its_configuration() {
    let world = World::new();
    world.frames(12);
    let run = |source: &str| {
        let printed = world.eval(&format!(
            "local config = game:GetService('CoreGuiConfiguration')
             local list = config.PlayerListConfiguration
             {source}
             print(list.Enabled, list.Open)"
        ));
        world.frames(2);
        printed
    };
    assert_eq!(run("assert(#config:GetChildren() == 3)"), ["true true"]);
    run("list.Open = false");
    assert!(!shows(&world));
    // Tab changes what a script reads.
    world.key(Key::Tab, true);
    world.frames(2);
    world.key(Key::Tab, false);
    assert_eq!(run(""), ["true true"]);
    assert!(shows(&world));
    run("list.Enabled = false");
    assert!(!shows(&world));
    run("list.Enabled = true");
    assert!(shows(&world));
}

#[test]
fn a_small_touch_screen_starts_with_it_closed() {
    let world = World::new();
    world.frames(12);
    let size = |size: [f32; 2]| world.runtime.set_viewport_size(size);
    size([800.0, 400.0]);
    assert!(shows(&world), "a small window is no touch screen");
    world.push(InputEvent::Devices(Devices {
        keyboard: false,
        mouse: false,
        touch: true,
        touch_screen: true,
        accelerometer: false,
        gyroscope: false,
    }));
    assert!(!shows(&world));
    size([1280.0, 720.0]);
    assert!(shows(&world));
}

#[test]
fn fifty_players_are_put_on_it_over_many_frames() {
    let world = World::new();
    world.frames(12);
    for id in 2..=50 {
        join(&world, id, &format!("P{id}"));
    }
    world.eval(&format!(
        "{PRELUDE}
        for at, player in Players:GetPlayers() do
            for _, name in {{ 'A', 'B', 'C', 'D' }} do stat(player, name, at) end
        end"
    ));
    let labels = || -> usize {
        let count = world.eval(
            r#"
            local labels = 0
            for _, one in game.Players.LocalPlayer.PlayerGui.DefaultPlayerList:GetDescendants() do
                if one:IsA("TextLabel") then labels += 1 end
            end
            print(labels)
            "#,
        );
        count[0].parse().unwrap()
    };
    let mut before = labels();
    for _ in 0..60 {
        world.frames(1);
        let now = labels();
        assert!(now - before <= 13, "{} labels in one frame", now - before);
        before = now;
    }
    // A name and four stats for each, and the line over them.
    assert_eq!(before, 50 * 5 + 5);
    let shown = lines(&world);
    assert_eq!(shown.len(), 51);
    assert_eq!(shown[1], "P50y 50 50 50 50");
    // It is no taller than half the screen, and scrolls.
    let fits = "local list = Players.Player.PlayerGui.DefaultPlayerList.Back.List
        print(list.AbsoluteSize.Y <= 360, list.AbsoluteCanvasSize.Y > 1300)";
    assert_eq!(eval(&world, fits), ["true true"]);
}

/// What a frame costs with the list and without it, while a stat of each of 50 players
/// changes in every one.
#[test]
#[ignore = "a timing, for a release build: cargo test --release -p placewright-starter --test player_list -- --ignored --nocapture"]
#[allow(clippy::disallowed_types)]
fn how_long_a_frame_takes_with_fifty_players() {
    let time = |on: bool| {
        let world = World::new();
        world.eval("game.Players.CharacterAutoLoads = false");
        for id in 2..=50 {
            join(&world, id, &format!("P{id}"));
        }
        world.eval(&format!(
            "{PRELUDE}
            game:GetService('StarterGui'):SetCoreGuiEnabled(Enum.CoreGuiType.PlayerList, {on})
            for at, player in Players:GetPlayers() do
                for _, name in {{ 'A', 'B', 'C', 'D' }} do stat(player, name, at) end
            end
            game:GetService('RunService').Heartbeat:Connect(function()
                for _, player in Players:GetPlayers() do
                    player.leaderstats.A.Value += math.random(5)
                end
            end)"
        ));
        let mut took: Vec<f64> = (0..300)
            .map(|_| {
                let start = std::time::Instant::now();
                world.frames(1);
                start.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        took.sort_by(f64::total_cmp);
        (took[150], took[299])
    };
    for on in [false, true] {
        let (middle, most) = time(on);
        println!("list {on}: {middle:.2} ms in the middle, {most:.2} ms at most");
    }
}
