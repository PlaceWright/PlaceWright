//! A packaged game: the runtime finds its pack attached to it or beside it, and
//! reads the place it starts in from it.

use placewright_assets::content;
use placewright_pack::image::Effort;
use placewright_pack::{Kind, Sides};
use placewright_roles::{PlaceId, BUILD_ID};

use super::friends::save;
use super::network::PLACE;
use crate::session::pack::{self, Found};

/// A place file's text as a pack holds the place: baked whole.
pub(super) fn baked(place: &str) -> Vec<u8> {
    let mut model =
        placewright_place::load(place.as_bytes(), &placewright_testkit::places::classes()).unwrap();
    placewright_replication::snapshot::write_whole(
        &mut model,
        Some(placewright_classdata::wire::encode_other),
    )
    .unwrap()
}

fn bundle() -> Vec<u8> {
    let mut builder = content::engine_with(Effort::Quick).unwrap();
    builder.add(&content::place_id(3), Kind::Place, baked(PLACE));
    builder.add(&content::place_view_id(3), Kind::PlaceView, Vec::new());
    content::set_start(&mut builder, 3);
    builder.set_game("My Game");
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
    let bundle = bundle();
    std::fs::write(&beside, &bundle).unwrap();
    let found = pack::find(None, &program).unwrap();
    assert_eq!(found, Found::Beside(beside.clone()));
    assert_eq!(found.game_name(), "MyGame");
    assert_eq!(pack::place(&found, None).unwrap(), baked(PLACE));

    // Attached is looked for before beside.
    let mut attached = b"MZ pretend this is the runtime".repeat(100);
    attached.extend(bundle);
    std::fs::write(&program, attached).unwrap();
    let found = pack::find(None, &program).unwrap();
    assert_eq!(found, Found::Attached(program.clone()));
    assert_eq!(pack::place(&found, None).unwrap(), baked(PLACE));
    assert_eq!(pack::place(&found, Some(PlaceId(3))).unwrap(), baked(PLACE));
    assert!(pack::place(&found, Some(PlaceId(4))).is_err());
    let content = pack::Content::read(Some(&found), None).unwrap();
    assert!(content.open(Some(&found)).is_ok());

    // And one given by name before either.
    let given = beside.display().to_string();
    assert_eq!(
        pack::find(Some(&given), &program),
        Some(Found::Given(given.clone()))
    );
}
