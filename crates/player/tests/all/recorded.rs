//! Recorded input, played hidden through a game of two places: the mouse goes where the
//! recording puts it, as a person's does, and the recording goes on after a teleport.
//! Skipped where no window or graphics adapter can be had.

use std::process::Command;

use placewright_assets::{content, write_bundle};
use placewright_core::{DataModel, Value};
use placewright_pack::image::Effort;
use placewright_pack::{PackBuilder, Place, Sides};
use placewright_roles::BUILD_ID;
use placewright_testkit::{process, tree};
use placewright_testworld::{floor, spawn_location};

const LOBBY: u64 = 101;
const ARENA: u64 = 102;

/// Says what the mouse does over a button that fills some of the window, and teleports
/// when it is clicked.
const LOBBY_CLIENT: &str = r#"
local input = game:GetService("UserInputService")
local player = game:GetService("Players").LocalPlayer
local screen = Instance.new("ScreenGui")
screen.IgnoreGuiInset = true
screen.Parent = player:WaitForChild("PlayerGui")
local button = Instance.new("TextButton")
button.Position = UDim2.fromOffset(500, 280)
button.Size = UDim2.fromOffset(100, 50)
button.Parent = screen
local mouse = player:GetMouse()
local function at() return tostring(input:GetMouseLocation()) end
button.MouseEnter:Connect(function() print("lobby enter", at()) end)
button.MouseLeave:Connect(function() print("lobby leave", at()) end)
button.MouseButton1Down:Connect(function() print("lobby down", at()) end)
button.MouseButton1Up:Connect(function() print("lobby up", at()) end)
local clicks = 0
button.Activated:Connect(function(with)
    clicks += 1
    print("lobby activated", with.UserInputType.Name, at(), mouse.X, mouse.Y)
    if clicks == 2 then game:GetService("TeleportService"):Teleport(102) end
end)
"#;

const ARENA_CLIENT: &str = r#"
local input = game:GetService("UserInputService")
input.InputBegan:Connect(function(with)
    if with.UserInputType == Enum.UserInputType.MouseButton1 then
        print("arena down", input:GetMouseLocation())
    end
end)
input.InputEnded:Connect(function(with)
    if with.UserInputType == Enum.UserInputType.MouseButton1 then
        print("arena up", input:GetMouseLocation())
    end
end)
"#;

fn place(client: &str) -> DataModel {
    let mut model = tree::model();
    floor(&mut model, "Baseplate");
    spawn_location(&mut model, "SpawnLocation", [0.0, 0.5, 0.0]);
    let starter = model.create_service("StarterPlayer").unwrap();
    let scripts = model.create_unchecked("StarterPlayerScripts").unwrap();
    model.set_parent(scripts, Some(starter)).unwrap();
    let script = model.create("LocalScript").unwrap();
    model
        .set_unchecked(script, "Source", Value::string(client))
        .unwrap();
    model.set_parent(script, Some(scripts)).unwrap();
    model
}

fn game() -> PackBuilder {
    let mut builder = content::engine_with(Effort::Quick).unwrap();
    for (id, client) in [(LOBBY, LOBBY_CLIENT), (ARENA, ARENA_CLIENT)] {
        let mut model = place(client);
        content::add_place(&mut builder, id, &mut model).unwrap();
        content::add_place_view(&mut builder, id, &mut model).unwrap();
    }
    content::set_start(&mut builder, LOBBY);
    let named = |id, start| Place {
        id,
        max_players: 1,
        start,
    };
    builder.set_places(5, vec![named(LOBBY, true), named(ARENA, false)]);
    builder
}

#[test]
fn a_recording_works_the_mouse_and_goes_on_after_a_teleport() {
    let dir = process::folder(env!("CARGO_TARGET_TMPDIR"), "recorded", "teleport");
    let pack = dir.join("game.pwpack");
    write_bundle(&game().build(BUILD_ID, Sides::BOTH).unwrap(), &pack).unwrap();
    let after = dir.join("after.png");
    // The server is given time to answer the second click with the teleport before what is
    // due in the arena, as the lobby's recording runs on until it does.
    let input = format!(
        "1.0 pointer 300 300\n1.1 click 550 305\n1.3 drag 510 290 590 320 0.2\n\
         4.0 timings the lobby\n5.5 print by now in the arena\n5.6 drag 400 200 500 300 0.2\n\
         6.0 screenshot {}\n6.0 timings the arena\n6.1 close\n",
        after.display()
    );
    let recorded = dir.join("input.txt");
    std::fs::write(&recorded, input).unwrap();
    let mut player = Command::new(env!("CARGO_BIN_EXE_placewright-player"));
    player
        .args([
            "--hidden",
            "--timings",
            "--quality",
            "1",
            "--size",
            "640x360",
            "--pack",
        ])
        .arg(&pack)
        .arg("--save")
        .arg(dir.join("save"))
        .arg("--input")
        .arg(&recorded);
    let Some(output) = process::drawn(&mut player, std::env::var_os) else {
        return;
    };
    let said = String::from_utf8_lossy(&output.stdout);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}\n{errors}");
    let lines: Vec<&str> = said
        .lines()
        .filter(|line| line.starts_with("lobby") || line.starts_with("arena"))
        .collect();
    let wanted = [
        "lobby enter 550, 305",
        "lobby down 550, 305",
        "lobby up 550, 305",
        // `Mouse` counts from below the top bar.
        "lobby activated MouseButton1 550, 305 550 247",
        "lobby down 510, 290",
        "lobby up 590, 320",
        "lobby activated MouseButton1 590, 320 590 262",
        "arena down 400, 200",
        "arena up 500, 300",
    ];
    assert_eq!(lines, wanted, "{errors}");
    assert!(errors.contains(": by now in the arena"), "{errors}");
    assert_eq!(process::picture(&after).width, 640);
    // The frames of each place are summed up apart, and those after the last such line as
    // the run ends.
    let summed: Vec<(&str, u32)> = errors
        .lines()
        .filter_map(|line| line.strip_prefix("placewright-player: timings "))
        .filter_map(|line| line.split_once(" frames of play in ")?.0.split_once(": "))
        .map(|(label, frames)| (label, frames.parse().unwrap()))
        .collect();
    let labels: Vec<&str> = summed.iter().map(|(label, _)| *label).collect();
    assert_eq!(labels, ["the lobby", "the arena", "the rest"], "{errors}");
    // A hidden recording draws 60 frames a simulated second. The frame that left for the
    // arena was not one of play.
    let frames: Vec<u32> = summed.iter().map(|(_, frames)| *frames).collect();
    assert!((235..=242).contains(&frames[0]), "{errors}");
    assert!((110..=125).contains(&frames[1]), "{errors}");
    assert!((1..=8).contains(&frames[2]), "{errors}");
}
