//! What the default scripts that show something share, and the lines their errors name.

use crate::support::World;
use placewright_gui::build::palette;
use placewright_script::OutputLevel;
use placewright_starter::defaults::{SELECTION, TOOLS};
use placewright_testkit::STEP;

const KIT: &str = include_str!("../../../../assets/scripts/kit.luau");
const SELECTION_FILE: &str = include_str!("../../../../assets/scripts/selection.luau");
const TOOLS_FILE: &str = include_str!("../../../../assets/scripts/tools.luau");

#[test]
fn a_script_keeps_its_lines_after_the_kit() {
    for (script, file) in [(SELECTION, SELECTION_FILE), (TOOLS, TOOLS_FILE)] {
        let kit = script.source.strip_suffix(file).unwrap();
        assert!(kit.starts_with("local kit = {}") && !kit.contains(['\r', '\n']));
    }
}

#[test]
fn an_error_in_a_default_script_names_the_line_of_its_file() {
    let world = World::new();
    world.frames(2);
    // A copy of what may not be copied is nil, which the script does not expect.
    world.eval(
        r#"
        local gui = Instance.new("ScreenGui", game.Players.LocalPlayer.PlayerGui)
        local button = Instance.new("TextButton", gui)
        local own = Instance.new("Frame")
        own.Archivable = false
        button.SelectionImageObject = own
        game:GetService("GuiService").SelectedObject = button
        "#,
    );
    world.runtime.step(STEP);
    world.runtime.render_step(STEP);
    let at = SELECTION_FILE
        .lines()
        .position(|line| line.trim() == "image.Visible = true");
    let named = format!("{}:{}:", SELECTION.name, at.unwrap() + 1);
    let output = world.output.borrow();
    let error = output
        .iter()
        .find(|(level, _)| *level != OutputLevel::Print);
    let (_, error) = error.expect("an error");
    assert!(error.contains(&named), "{error}, not {named}");
}

#[test]
fn the_kit_has_the_colours_of_the_core_interface() {
    for (name, [r, g, b]) in [
        ("DARK", palette::DARK),
        ("PANEL", palette::PANEL),
        ("PART", palette::PART),
        ("LIGHT", palette::LIGHT),
        ("QUIET", palette::QUIET),
    ] {
        let line = format!("kit.{name} = Color3.fromRGB({r}, {g}, {b})");
        assert!(KIT.lines().any(|own| own == line), "{line}");
    }
}
