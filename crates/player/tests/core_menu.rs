//! The core menu, played hidden on the Baseplate with recorded input: Escape opens it,
//! the game hears nothing meanwhile, and Leave ends the game. Skipped where no window or
//! graphics adapter can be had, as on a machine with no graphics card.

use std::process::Command;

use placewright_pack::image::decode_png;
use placewright_testkit::{places, process};

const SCRIPT: &str = r#"
local Gui = game:GetService("GuiService")
local Input = game:GetService("UserInputService")
task.wait()
print("said bar", Gui.TopbarInset.Min.X)
Gui.MenuOpened:Connect(function() print("said opened", Gui.MenuIsOpen) end)
Gui.MenuClosed:Connect(function() print("said closed", Gui.MenuIsOpen) end)
Input.InputBegan:Connect(function(input) print("said", input.KeyCode.Name, input.UserInputType.Name) end)
Input.InputEnded:Connect(function(input) print("said end", input.KeyCode.Name) end)
"#;

#[test]
fn escape_opens_the_menu_over_the_game_and_leave_ends_it() {
    let dir = process::folder(env!("CARGO_TARGET_TMPDIR"), "core-menu", "played");
    let script = dir.join("script.luau");
    std::fs::write(&script, SCRIPT).unwrap();
    let picture = |name: &str| dir.join(format!("{name}.png"));
    let shot = |name: &str| picture(name).to_str().unwrap().replace('\\', "/");
    // The pointer starts at the corner. The menu is 640 by 264 in the middle of the
    // picture, and Leave is the left of its foot. An Escape after it would close the menu of a
    // game that had not ended.
    let input = format!(
        "0.5 screenshot {}\n0.6 key down W\n0.9 key down Escape\n0.9 key up Escape\n\
         1.0 key down E\n1.0 key up E\n1.3 screenshot {}\n\
         1.4 key down Escape\n1.4 key up Escape\n1.6 key down Q\n1.6 key up Q\n\
         1.7 move 30 30\n1.8 button down Left\n1.9 button up Left\n\
         2.1 move 400 460\n2.3 button down Left\n2.4 button up Left\n3.0 key down Escape\n10 close\n",
        shot("closed"),
        shot("open"),
    );
    let recorded = dir.join("input.txt");
    std::fs::write(&recorded, input).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_placewright-player"))
        .arg(places::path(places::BASEPLATE))
        .args(["--hidden", "--size", "1280x720", "--save"])
        .arg(dir.join("save"))
        .arg("--script")
        .arg(&script)
        .arg("--input")
        .arg(&recorded)
        .args(process::gpu(std::env::var_os(process::SOFTWARE_VARIABLE)))
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    if errors.contains("no graphics adapter")
        || errors.contains("cannot open a window")
        || errors.contains("cannot start")
        || errors.contains("cannot draw to the window")
    {
        process::no_graphics(std::env::var_os(process::REQUIRE_VARIABLE), &errors);
        return;
    }
    assert!(output.status.success(), "{errors}");
    let text = String::from_utf8_lossy(&output.stdout);
    let said: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with("said"))
        .collect();
    // W is let go of as the menu opens; E and the clicks are the menu's; Q, with it
    // closed, is the game's; and the run ends by Leave, with the menu open.
    assert_eq!(
        said,
        [
            "said bar 116",
            "said W Keyboard",
            "said end W",
            "said opened true",
            "said closed false",
            "said Q Keyboard",
            "said end Q",
            "said opened true",
        ],
        "{errors}"
    );

    let read = |name: &str| decode_png(&std::fs::read(picture(name)).unwrap()).unwrap();
    let (closed, open) = (read("closed"), read("open"));
    let at = |image: &placewright_pack::image::Rgba, x: u32, y: u32| {
        let start = ((y * image.width + x) * 4) as usize;
        [0, 1, 2].map(|i| i32::from(image.rgba[start + i]))
    };
    // The stem of the mark is white and the button round it dark. The chat's button is
    // beside it, then the player list's, and then the sky.
    assert_eq!(at(&closed, 28, 32), [255; 3]);
    let sum = |of: [i32; 3]| of.iter().sum::<i32>();
    assert!(sum(at(&closed, 17, 29)) * 2 < sum(at(&closed, 180, 29)));
    // The game is dimmed behind the open menu.
    let light = |image| sum(at(image, 200, 650));
    assert!(light(&open) * 10 < light(&closed) * 8);
}
