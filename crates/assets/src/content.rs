//! The engine's own assets, as a pack's content: the images drawn in code, the
//! default rig and its clips, under content ids of our own, and the references a
//! place uses for the defaults they stand for.

use placewright_core::DataModel;
use placewright_pack::image::{self, Effort};
use placewright_pack::{Kind, PackBuilder};
use placewright_render::sky::SkyFace;
use placewright_render::Image;
use placewright_rig::bundled;
use placewright_scene::{avatar, placeholders};

/// The grid on the baseplate.
pub const GRID: &str = "placewright://textures/grid";
/// The mark on a spawn location.
pub const SPAWN: &str = "placewright://textures/spawn-location";
/// The four sides of the sky.
pub const SKY_SIDE: &str = "placewright://sky/side";
/// The top of the sky.
pub const SKY_UP: &str = "placewright://sky/up";
/// The bottom of the sky.
pub const SKY_DOWN: &str = "placewright://sky/down";
/// The sun.
pub const SUN: &str = "placewright://sky/sun";
/// The moon.
pub const MOON: &str = "placewright://sky/moon";

/// The content id of a place as a client is first told of it.
pub fn place_view_id(place: u64) -> String {
    format!("placewright://places/{place}/view")
}

/// Each image the engine draws for a place's defaults: its own id, the reference
/// the place uses, and the image.
fn defaults() -> Vec<(&'static str, &'static str, Image)> {
    vec![
        (GRID, placeholders::GRID, placeholders::grid()),
        (SPAWN, placeholders::SPAWN, placeholders::spawn_mark()),
        (
            SKY_SIDE,
            placeholders::SKY_SIDE,
            placeholders::sky(SkyFace::Front),
        ),
        (SKY_UP, placeholders::SKY_UP, placeholders::sky(SkyFace::Up)),
        (
            SKY_DOWN,
            placeholders::SKY_DOWN,
            placeholders::sky(SkyFace::Down),
        ),
        (SUN, placeholders::SUN, placeholders::sun()),
        (MOON, placeholders::MOON, placeholders::moon()),
    ]
}

/// The engine's own assets: the default images under our ids, each place reference
/// they stand for as an alias, the default character's images, the default rig and
/// the default clips. Images are compressed as small as they go.
pub fn engine() -> Result<PackBuilder, String> {
    engine_with(Effort::Small)
}

/// [`engine`], compressing images with the given effort.
pub fn engine_with(effort: Effort) -> Result<PackBuilder, String> {
    let png =
        |image: &Image| image::encode_png_with(image.width(), image.height(), image.rgba(), effort);
    let mut pack = PackBuilder::new();
    for (id, reference, image) in defaults() {
        pack.add(id, Kind::Image, png(&image)?);
        pack.alias(reference, id);
    }
    for (id, image) in avatar::all() {
        pack.add(id, Kind::Image, png(&image)?);
    }
    pack.add(
        bundled::DEFAULT_RIG,
        Kind::Rig,
        bundled::RIG_TEXT.as_bytes().to_vec(),
    );
    for (id, text) in bundled::CLIP_TEXTS {
        pack.add(id, Kind::Animation, text.as_bytes().to_vec());
    }
    Ok(pack)
}

/// Adds a place as a client is first told of it, under [`place_view_id`].
pub fn add_place_view(
    pack: &mut PackBuilder,
    place: u64,
    model: &mut DataModel,
) -> Result<(), String> {
    let bytes = placewright_replication::snapshot::write(
        model,
        Some(placewright_classdata::wire::encode_other),
    )
    .map_err(|error| format!("cannot write the place for a client: {error}"))?;
    pack.add(&place_view_id(place), Kind::PlaceView, bytes);
    Ok(())
}
