//! A packaged game: the runtime finds its pack attached to it or beside it, and
//! reads the place it starts in from it.

use placewright_pack::{Kind, Sides};
use placewright_roles::BUILD_ID;

use super::friends::save;
use super::network::PLACE;
use crate::pack::{self, Found};

fn bundle() -> Vec<u8> {
    let mut builder = placewright_assets::content::engine().unwrap();
    let place = PLACE.as_bytes().to_vec();
    builder.add(pack::START_PLACE, Kind::Place, place);
    builder.build(BUILD_ID, Sides::BOTH).unwrap().bundle()
}

#[test]
fn the_runtime_finds_its_pack_given_then_attached_then_beside() {
    let folder = save("packaged", "game");
    let program = folder.join("MyGame.exe");
    std::fs::write(&program, b"MZ pretend this is the runtime".repeat(100)).unwrap();
    // None: the player is told what is missing, by name.
    assert_eq!(pack::find(None, &program), None);
    let words = pack::missing(&program);
    assert!(
        words.contains("`MyGame.pwpack`") && words.contains("`MyGame.exe`"),
        "{words}"
    );

    // Beside it, under its name: the default layout.
    let beside = folder.join("MyGame.pwpack");
    std::fs::write(&beside, bundle()).unwrap();
    let found = pack::find(None, &program).unwrap();
    assert_eq!(found, Found::Beside(beside.clone()));
    assert_eq!(found.game_name(), "MyGame");
    assert_eq!(pack::start_place(&found).unwrap(), PLACE.as_bytes());

    // Attached is looked for before beside.
    let mut attached = b"MZ pretend this is the runtime".repeat(100);
    attached.extend(bundle());
    std::fs::write(&program, attached).unwrap();
    let found = pack::find(None, &program).unwrap();
    assert_eq!(found, Found::Attached(program.clone()));
    assert_eq!(pack::start_place(&found).unwrap(), PLACE.as_bytes());
    assert!(pack::open(Some(&found)).is_ok());

    // And one given by name before either.
    let given = beside.display().to_string();
    assert_eq!(
        pack::find(Some(&given), &program),
        Some(Found::Given(given.clone()))
    );
}
