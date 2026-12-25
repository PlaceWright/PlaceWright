//! First person, played hidden on the Baseplate and looked at pixel by pixel: nothing of
//! the player's own character shows. Skipped where no window or graphics adapter can be
//! had, as on a machine with no graphics card.

use std::process::Command;

use placewright_pack::image::decode_png;
use placewright_testkit::{places, process};

/// Draws the character that the camera hid as it would look, on P, and takes it out of
/// the picture altogether on L. There is no chat, which would fade. It casts no shadow, so that only itself is compared.
const SCRIPT: &str = r#"
local chat = game:GetService("TextChatService")
chat:WaitForChild("ChatWindowConfiguration").Enabled = false
chat:WaitForChild("ChatInputBarConfiguration").Enabled = false
local character = game.Players.LocalPlayer.Character or game.Players.LocalPlayer.CharacterAdded:Wait()
local function each(with)
    for _, drawn in character:GetDescendants() do
        if drawn:IsA("BasePart") or drawn:IsA("Decal") then with(drawn) end
    end
end
game:GetService("RunService"):BindToRenderStep("NoShadow", 1, function()
    each(function(drawn) if drawn:IsA("BasePart") then drawn.CastShadow = false end end)
end)
local shown = false
game:GetService("RunService"):BindToRenderStep("Show", 2000, function()
    if shown then each(function(drawn) drawn.LocalTransparencyModifier = 0 end) end
end)
game:GetService("UserInputService").InputBegan:Connect(function(input)
    if input.KeyCode == Enum.KeyCode.P then
        shown = true
    elseif input.KeyCode == Enum.KeyCode.L then
        shown = false
        each(function(drawn) drawn.Transparency = 1 end)
        for _, worn in character:GetChildren() do
            if worn:IsA("Clothing") or worn:IsA("ShirtGraphic") then worn:Destroy() end
        end
    end
end)
"#;

#[test]
fn nothing_of_the_players_own_character_shows_in_first_person() {
    let dir = process::folder(env!("CARGO_TARGET_TMPDIR"), "first-person", "pictures");
    let script = dir.join("script.luau");
    std::fs::write(&script, SCRIPT).unwrap();
    let picture = |name: &str| dir.join(format!("{name}.png"));
    let shot = |name: &str| picture(name).to_str().unwrap().replace('\\', "/");
    // Looking down, which is where its body is.
    let input = format!(
        "1.0 wheel 20\n2.0 move 0 400\n3.0 screenshot {}\n3.1 key down P\n3.5 screenshot {}\n\
         3.6 key down L\n4.0 screenshot {}\n4.1 close\n",
        shot("hidden"),
        shot("shown"),
        shot("gone")
    );
    let recorded = dir.join("input.txt");
    std::fs::write(&recorded, input).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_placewright-player"))
        .arg(places::path(places::BASEPLATE))
        .args(["--hidden", "--size", "640x400", "--save"])
        .arg(dir.join("save"))
        .arg("--script")
        .arg(&script)
        .arg("--input")
        .arg(&recorded)
        .args(process::gpu(std::env::var_os(process::SOFTWARE_VARIABLE)))
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    if said.contains("no graphics adapter")
        || said.contains("cannot open a window")
        || said.contains("cannot start")
        || said.contains("cannot draw to the window")
    {
        process::no_graphics(std::env::var_os(process::REQUIRE_VARIABLE), &said);
        return;
    }
    assert!(output.status.success(), "{said}");
    let read = |name: &str| decode_png(&std::fs::read(picture(name)).unwrap()).unwrap();
    let [hidden, shown, gone] = ["hidden", "shown", "gone"].map(read);
    let pixels = gone.rgba.chunks_exact(4);
    let differ = |image: &placewright_pack::image::Rgba| {
        let both = image.rgba.chunks_exact(4).zip(pixels.clone());
        both.filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 6))
            .count()
    };
    // Where the camera does not hide it, it fills a good part of the picture.
    assert!(differ(&shown) > 20_000, "{} pixels", differ(&shown));
    assert_eq!(differ(&hidden), 0, "some of the character shows");
}
