//! What a server's script changes in the default animation script of a character: its
//! player's client plays it, and everybody sees it.

use super::*;

/// As Roblox's guide to default animations has it: other animations for every character, set
/// by a server's script as the character is added. The dances stand in for a game's own.
const ON_ADDED: &str = r#"
    local function dress(character)
        local animate = character:WaitForChild("Animate")
        animate.run.RunAnim.AnimationId = "placewright://animations/dance"
        animate.jump.JumpAnim.AnimationId = "placewright://animations/wave"
        animate.idle.Animation1.AnimationId = "placewright://animations/dance2"
        animate.idle.Animation2.AnimationId = "placewright://animations/dance2"
    end
    local function watch(player)
        player.CharacterAdded:Connect(dress)
        if player.Character then dress(player.Character) end
    end
    local Players = game:GetService("Players")
    Players.PlayerAdded:Connect(watch)
    for _, player in Players:GetPlayers() do watch(player) end
"#;

const ADA: &str = "workspace.Ada.Animate";

fn run(game: &Game, source: &str) {
    let ran = game.server.run_source("change", source);
    assert_ne!(
        ran,
        placewright_script::Outcome::Failed,
        "{:?}",
        game.server_printed()
    );
}

fn key(game: &Game, key: Key, down: bool) {
    for index in 0..game.clients.len() {
        game.push_input(
            index,
            match down {
                true => InputEvent::KeyDown(key),
                false => InputEvent::KeyUp(key),
            },
        );
    }
}

/// Whether every client has every character play these, and nothing else.
#[track_caller]
fn all_play(game: &Game, names: &[&str], clips: &[&str]) {
    let wanted: Vec<String> = clips
        .iter()
        .map(|clip| format!("placewright://animations/{clip}"))
        .collect();
    for index in 0..game.clients.len() {
        for name in names {
            let found = playing(&animator_of(game, index, name));
            assert_eq!(found, wanted, "{name} as client {index} sees it");
        }
    }
}

/// What a client says of its own player's character, or of another's.
fn says(game: &Game, index: usize, source: &str) -> Vec<String> {
    let joined = &game.clients[index];
    joined.output.borrow_mut().clear();
    joined.client.runtime.run_source("says", source);
    texts(&joined.output)
}

#[test]
fn what_a_server_script_sets_as_a_character_is_added_is_what_everyone_sees_it_play() {
    let mut game = Game::new(place());
    run(&game, ON_ADDED);
    game.join("Ada");
    game.join("Bob");
    game.frames(60);
    all_play(&game, &["Ada", "Bob"], &["dance2"]);

    // One that joins late plays them, and sees them on those that are here.
    game.join("Cid");
    game.frames(60);
    all_play(&game, &NAMES, &["dance2"]);
    for index in 0..3 {
        let own = r#"
            local all = {}
            for _, child in game.Players.LocalPlayer.Character:GetChildren() do
                if child.Name == "Animate" then table.insert(all, child.run.RunAnim.AnimationId) end
            end
            print(#all, all[1])
        "#;
        let said = says(&game, index, own);
        assert_eq!(said, ["1 placewright://animations/dance"]);
    }

    key(&game, Key::W, true);
    game.frames(60);
    all_play(&game, &NAMES, &["dance", "dance2"]);
    key(&game, Key::W, false);
    game.frames(40);
    key(&game, Key::Space, true);
    game.frames(6);
    for (index, name) in NAMES.iter().enumerate() {
        let own = playing(&animator_of(&game, index, name));
        assert!(own.iter().any(|clip| clip.ends_with("wave")), "{own:?}");
    }
    key(&game, Key::Space, false);
    game.frames(120);

    // The next character has the script as it comes, and the server's script sets it again.
    run(
        &game,
        "for _, player in game.Players:GetPlayers() do player:LoadCharacter() end",
    );
    game.frames(60);
    all_play(&game, &NAMES, &["dance2"]);
}

#[test]
fn a_character_that_comes_again_has_the_script_as_it_was() {
    let mut game = Game::new(place());
    game.join("Ada");
    game.join("Bob");
    game.frames(30);
    all_play(&game, &["Ada", "Bob"], &["idle"]);
    run(
        &game,
        r#"
        for _, animation in workspace.Ada.Animate.idle:GetChildren() do
            animation.AnimationId = "placewright://animations/dance"
        end
        "#,
    );
    game.frames(30);
    all_play(&game, &["Ada"], &["dance"]);
    all_play(&game, &["Bob"], &["idle"]);
    run(&game, "game.Players.Ada:LoadCharacter()");
    game.frames(60);
    all_play(&game, &["Ada", "Bob"], &["idle"]);
}

#[test]
fn a_change_later_in_the_game_leaves_what_the_client_changed_itself() {
    let mut game = Game::new(place());
    game.join("Ada");
    game.join("Bob");
    game.frames(30);
    let before = game.clients[1].client.replicated();
    says(
        &game,
        0,
        &format!(
            r#"
            {ADA}.climb.ClimbAnim.AnimationId = "placewright://animations/laugh"
            local own = Instance.new("Animation")
            own.Name, own.AnimationId = "Own", "placewright://animations/point"
            own.Parent = {ADA}.jump
            _G.idle = {ADA}.idle.Animation1
            "#
        ),
    );
    // An Animation with a Weight, one less, and another Weight.
    run(
        &game,
        &format!(
            r#"
            local more = Instance.new("Animation")
            more.Name, more.AnimationId = "More", "placewright://animations/dance3"
            local weight = Instance.new("NumberValue")
            weight.Name, weight.Value, weight.Parent = "Weight", 5, more
            more.Parent = {ADA}.idle
            {ADA}.idle.Animation2:Destroy()
            {ADA}.idle.Animation1.Weight.Value = 0
            _G.more = more
            "#
        ),
    );
    game.frames(30);
    all_play(&game, &["Ada"], &["dance3"]);
    let holds = format!(
        r#"
        local names = {{}}
        for _, child in {ADA}.idle:GetChildren() do
            table.insert(names, child.Name .. " " .. child.Weight.Value)
        end
        print(table.concat(names, ", "))
        print({ADA}.climb.ClimbAnim.AnimationId, {ADA}.jump:FindFirstChild("Own"))
        print(_G.idle == {ADA}.idle.Animation1)
        "#
    );
    assert_eq!(
        says(&game, 0, &holds),
        [
            "Animation1 0, More 5",
            "placewright://animations/laugh Own",
            "true"
        ]
    );
    // What the client did is its own, and nobody else is told of the script.
    let server = game.server.runtime().model().borrow();
    let climb = find(&server, "Workspace.Ada.Animate.climb.ClimbAnim").unwrap();
    let climbs = server.read(climb).text("AnimationId").unwrap();
    assert_eq!(&*climbs, "placewright://animations/climb");
    drop(server);
    assert_eq!(game.clients[1].client.replicated(), before);
    assert_eq!(
        says(&game, 1, "print(workspace.Ada:FindFirstChild('Animate'))"),
        ["nil"]
    );

    // It is told of like any instance from then on.
    run(
        &game,
        &format!("_G.more:Destroy() {ADA}.idle.Animation1.Weight.Value = 1"),
    );
    game.frames(30);
    all_play(&game, &["Ada"], &["idle"]);
}

#[test]
fn a_server_script_turns_the_default_off_or_takes_it_away() {
    let mut game = Game::new(place());
    game.join("Ada");
    game.frames(30);
    let has = "print(#game.Players.LocalPlayer.Character:QueryDescendants('LocalScript'))";
    run(&game, &format!("{ADA}:Destroy()"));
    game.frames(5);
    assert_eq!(says(&game, 0, has), ["0"]);

    // And from every character as it is added, for one of the game's own.
    run(
        &game,
        r#"
        game:GetService("Players").PlayerAdded:Connect(function(player)
            player.CharacterAdded:Connect(function(character)
                character:WaitForChild("Animate"):Destroy()
            end)
        end)
        "#,
    );
    let bob = game.join("Bob");
    game.frames(30);
    assert_eq!(says(&game, bob, has), ["0"]);
    all_play(&game, &["Bob"], &[]);
    run(&game, "game.Players.Bob:LoadCharacter()");
    game.frames(30);
    assert_eq!(says(&game, bob, has), ["0"]);
    all_play(&game, &["Bob"], &[]);

    let cid = game.join("Cid");
    run(&game, "game.Players.Cid:LoadCharacter()");
    game.frames(30);
    assert_eq!(says(&game, cid, has), ["0"]);
}

#[test]
fn what_is_set_in_the_starter_container_is_in_every_character_after() {
    let mut game = Game::new(place());
    run(
        &game,
        "game.StarterPlayer.StarterCharacterScripts.Animate.idle.Animation1:Destroy()
        game.StarterPlayer.StarterCharacterScripts.Animate.idle.Animation2.AnimationId =
            'placewright://animations/dance'",
    );
    game.join("Ada");
    game.join("Bob");
    game.frames(30);
    all_play(&game, &["Ada", "Bob"], &["dance"]);
    run(&game, "game.Players.Ada:LoadCharacter()");
    game.frames(60);
    all_play(&game, &["Ada", "Bob"], &["dance"]);
}

#[test]
fn what_a_server_script_sets_stays_over_what_the_description_names() {
    let mut place = place();
    let starter = place.create_service("StarterPlayer").unwrap();
    let class = "HumanoidDescription";
    let looks = tree::named(&mut place, class, "StarterHumanoidDescription", starter);
    for property in ["IdleAnimation", "RunAnimation"] {
        place.set(looks, property, Value::Int(72)).unwrap();
    }
    let mut game = Game::new(place);
    run(
        &game,
        r#"
        game:GetService("Players").PlayerAdded:Connect(function(player)
            player.CharacterAdded:Connect(function(character)
                for _, animation in character:WaitForChild("Animate").idle:GetChildren() do
                    animation.AnimationId = "placewright://animations/dance"
                end
            end)
        end)
        "#,
    );
    game.join("Ada");
    game.join("Bob");
    game.frames(30);
    all_play(&game, &["Ada", "Bob"], &["dance"]);
    let run = "print(workspace.Ada.Animate.run.RunAnim.AnimationId)";
    assert_eq!(says(&game, 0, run), ["rbxassetid://72"]);
}
