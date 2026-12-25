use placewright_sound::Reading;

use super::World;

fn time(world: &World) -> f64 {
    let printed = world.printed("print(game:GetService('SoundService'):GetMixerTime())");
    printed[0].parse().unwrap()
}

#[test]
fn the_mixers_time_goes_on_whoever_keeps_it() {
    let world = World::new();
    world.seconds(1.0);
    assert!((time(&world) - 1.0).abs() < 1e-6);
    // The output's own time goes on from there, and never back.
    let at = |time| Reading {
        time,
        ..Reading::default()
    };
    world.measured(at(100.0));
    world.measured(at(100.5));
    assert!((time(&world) - 1.5).abs() < 1e-6);
    world.seconds(1.0);
    assert!((time(&world) - 1.5).abs() < 1e-6);
    world.measured(at(99.0));
    assert!((time(&world) - 1.5).abs() < 1e-6);
}

const LIST: &str = r#"
    local at = workspace:FindFirstChildWhichIsA("AudioListener", true)
    local out = game:GetService("SoundService"):FindFirstChildOfClass("AudioDeviceOutput")
    print(at and at.Parent.ClassName, out ~= nil)
    if at then print(at.Wire.Connected, at.Wire.TargetInstance == out) end
"#;

#[test]
fn a_client_has_a_listener_at_its_camera() {
    let world = World::played();
    world.printed(
        "game:GetService('SoundService').DefaultListenerLocation = Enum.ListenerLocation.None",
    );
    world.seconds(0.1);
    assert_eq!(world.printed(LIST), ["nil false"]);
    world.printed(
        "game:GetService('SoundService').DefaultListenerLocation = Enum.ListenerLocation.Camera",
    );
    world.seconds(0.1);
    assert_eq!(world.printed(LIST), ["Camera true", "true true"]);
    // One a script took away stays away.
    world.printed("workspace.CurrentCamera.AudioListener:Destroy()");
    world.seconds(0.1);
    assert_eq!(world.printed(LIST), ["nil true"]);
}

#[test]
fn or_at_its_character() {
    let world = World::played();
    world.printed(
        r#"
        local character = game.Players.LocalPlayer.Character
        character.PrimaryPart = character.Part
        game:GetService("SoundService").DefaultListenerLocation = Enum.ListenerLocation.Character
        "#,
    );
    world.seconds(0.1);
    assert_eq!(world.printed(LIST), ["Attachment true", "true true"]);
}

#[test]
fn a_server_has_none() {
    let world = World::new();
    world.printed(
        "game:GetService('SoundService').DefaultListenerLocation = Enum.ListenerLocation.Camera",
    );
    world.seconds(0.1);
    assert_eq!(world.printed(LIST), ["nil false"]);
}
