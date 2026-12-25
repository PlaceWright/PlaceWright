//! The numbers of the top bar, where what cannot read them writes them out.

use placewright_gui::bar::{BUTTON, BUTTON_TOP, EDGE, HEIGHT};

const PAGE: &str = include_str!("../../../browser/page/index.html");
const PLAYER_LIST: &str = include_str!("../../../../assets/scripts/player_list.luau");
const TOOLS: &str = include_str!("../../../../assets/scripts/tools.luau");

#[test]
fn the_page_and_the_default_scripts_have_the_bars_numbers() {
    let button = format!(
        "position: fixed; left: {EDGE}px; top: {BUTTON_TOP}px; \
         width: {BUTTON}px; height: {BUTTON}px;"
    );
    assert!(PAGE.contains(&button), "{button}");
    for line in [
        format!("local BUTTON = {BUTTON}"),
        format!("local FIRST = {EDGE}"),
    ] {
        assert!(PLAYER_LIST.lines().any(|own| own == line), "{line}");
    }
    let room = format!("ViewportSize.Y - {HEIGHT} -");
    assert!(TOOLS.contains(&room), "{room}");
}
