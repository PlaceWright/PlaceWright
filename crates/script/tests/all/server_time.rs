//! The time on the server, the persistent models of a player, and a file run as a script.
#![allow(clippy::unwrap_used)]

mod support;

use std::cell::Cell;
use std::rc::Rc;

use placewright_script::Outcome;
use support::World;

#[test]
fn the_time_on_the_server_is_followed_and_never_goes_back() {
    let world = World::real();
    let now = Rc::new(Cell::new(1000.0));
    let clock = now.clone();
    world.runtime.set_wall_clock(move || clock.get());
    let read = || {
        let said = world.printed("print(workspace:GetServerTimeNow())");
        said[0].parse::<f64>().unwrap()
    };
    assert_eq!(read(), 1000.0, "it is its own server until it hears of one");
    world.runtime.hear_server_time(1005.0);
    assert_eq!(read(), 1005.0, "the first word is taken as it is");
    now.set(1001.0);
    world.runtime.hear_server_time(1006.5);
    assert_eq!(read(), 1006.5, "a later time is taken as it is");
    world.runtime.hear_server_time(1006.1);
    assert_eq!(read(), 1006.5, "not back");
    now.set(1002.0);
    assert!(
        (read() - 1007.46).abs() < 1e-6,
        "a little of what is earlier"
    );
}

#[test]
fn a_player_has_the_persistent_models_before_a_character() {
    let world = World::real();
    world.printed(
        r#"
        workspace.PersistentLoaded:Connect(function(player)
            print("persistent", player.Name, player.Character)
        end)
        game:GetService("Players").PlayerAdded:Connect(function(player) print("added", player.Name) end)
        "#,
    );
    let user = placewright_script::User::default();
    world.runtime.add_player(&user).unwrap();
    let printed = {
        world.assert_no_errors();
        world.lines()
    };
    let words: Vec<&str> = printed
        .iter()
        .map(|line| line.split(' ').next().unwrap())
        .collect();
    assert_eq!(words, ["added", "persistent"]);
    assert!(printed[1].ends_with(" nil"), "{printed:?}");
}

#[test]
fn a_file_has_a_script_of_its_name() {
    let world = World::real();
    let source = "print(script.Name, script.ClassName, script.Parent) task.wait() print(script)";
    let outcome = world
        .runtime
        .run_file("some/dir\\probe.one.luau", source, "LocalScript");
    assert_ne!(outcome, Outcome::Failed);
    world.runtime.step(1.0 / 60.0);
    world.runtime.step(1.0 / 60.0);
    let printed = {
        world.assert_no_errors();
        world.lines()
    };
    assert_eq!(printed, ["probe.one LocalScript nil", "probe.one"]);
}

#[test]
fn a_face_is_at_rest_until_it_is_moved() {
    let world = World::real();
    let printed = world.printed(
        r#"
        local face = Instance.new("FaceControls")
        print(face.JawDrop, face.LeftEyeClosed, face:IsPropertyModified("JawDrop"))
        print(workspace.PredictionMode)
        print(pcall(function() workspace.PredictionMode = Enum.PredictionMode.On end))
        print((pcall(function() return workspace.UniqueId end)))
        "#,
    );
    assert_eq!(printed[..2], ["0 0 false", "Enum.PredictionMode.Automatic"]);
    assert!(printed[2].starts_with("false"), "{printed:?}");
    assert_eq!(printed[3], "false");
}

#[test]
fn the_pointers_image_has_two_spellings() {
    let world = World::real();
    let printed = world.printed(
        r#"
        local input = game:GetService("UserInputService")
        print(input.MouseIcon == "", input.MouseIconContent == Content.none)
        input.MouseIconContent = Content.fromUri("rbxassetid://5")
        print(input.MouseIcon)
        input.MouseIcon = "rbxassetid://6"
        print(input.MouseIconContent.Uri)
        "#,
    );
    assert_eq!(printed, ["true true", "rbxassetid://5", "rbxassetid://6"]);
    assert_eq!(world.runtime.mouse_icon(), "rbxassetid://6");
}
