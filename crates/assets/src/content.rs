//! The engine's own assets, as a pack's content: the images drawn in code, the
//! default rig with its cages and clips, the character's sounds and the fonts, under content ids of our own, and the references a
//! place uses for the defaults they stand for.

use std::rc::Rc;

use placewright_core::{ClassDb, DataModel};
use placewright_pack::image::{self, Effort};
use placewright_pack::{Kind, PackBuilder};
use placewright_render::sky::SkyFace;
use placewright_render::Image;
use placewright_rig::bundled;
use placewright_scene::effects::images as effects;
use placewright_scene::{avatar, placeholders, terrain, wardrobe};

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

pub use placewright_pack::ids::{
    place as place_id, place_view as place_view_id, START_PLACE, START_VIEW,
};

/// Makes `place` the start place: [`START_PLACE`] and [`START_VIEW`] stand for its
/// baked place and its view. Add both first.
pub fn set_start(pack: &mut PackBuilder, place: u64) {
    pack.alias(START_PLACE, &place_id(place));
    pack.alias(START_VIEW, &place_view_id(place));
}

/// Each default a place may name that the engine has an original of: the reference
/// the place uses, which is Roblox's, and the id of our own image that stands for it.
pub const REPLACEMENTS: [(&str, &str); 10] = [
    (placeholders::GRID, GRID),
    (placeholders::SPAWN, SPAWN),
    (placeholders::SKY_SIDE, SKY_SIDE),
    (placeholders::SKY_UP, SKY_UP),
    (placeholders::SKY_DOWN, SKY_DOWN),
    (placeholders::SUN, SUN),
    (placeholders::MOON, MOON),
    (effects::DEFAULT_PARTICLE, effects::PARTICLE),
    (effects::DEFAULT_FIRE, effects::FIRE),
    (effects::DEFAULT_SMOKE, effects::SMOKE),
];

/// The other files Studio ships that one of our originals stands for: the sky a new `Sky`
/// has, the face, and the sounds of a character that dies.
pub const SHIPPED: [(&str, &str); 11] = [
    ("rbxasset://textures/sky/sky512_bk.tex", SKY_SIDE),
    ("rbxasset://textures/sky/sky512_ft.tex", SKY_SIDE),
    ("rbxasset://textures/sky/sky512_lf.tex", SKY_SIDE),
    ("rbxasset://textures/sky/sky512_rt.tex", SKY_SIDE),
    ("rbxasset://textures/sky/sky512_up.tex", SKY_UP),
    ("rbxasset://textures/sky/sky512_dn.tex", SKY_DOWN),
    ("rbxasset://sky/sun.jpg", SUN),
    ("rbxasset://sky/moon.jpg", MOON),
    ("rbxasset://textures/face.png", avatar::FACE),
    ("rbxasset://sounds/uuhhh.mp3", placewright_sound::DEATH),
    ("rbxasset://sounds/ouch.ogg", placewright_sound::DEATH),
];

/// The images of a terrain material, as `assets/terrain` holds them: its colour, a tile
/// 512 pixels square, and its normal map and roughness map, 256 pixels square.
pub struct TerrainImages {
    /// The material's `Enum.Material` name, or one of [`terrain::side_names`].
    pub name: &'static str,
    pub colour: &'static [u8],
    pub normal: &'static [u8],
    pub roughness: &'static [u8],
}

/// The images of each name in a folder of `assets/terrain`: `<file>.png`,
/// `<file>-normal.png` and `<file>-roughness.png`.
macro_rules! terrain_images {
    ($folder:literal, $($name:literal: $file:literal,)*) => {
        [$(TerrainImages {
            name: $name,
            colour: include_bytes!(concat!($folder, $file, ".png")),
            normal: include_bytes!(concat!($folder, $file, "-normal.png")),
            roughness: include_bytes!(concat!($folder, $file, "-roughness.png")),
        },)*]
    };
}

/// The images of each terrain material. Each goes in the pack as it is, under
/// [`terrain::image_id`], [`terrain::normal_id`] and [`terrain::roughness_id`].
pub const TERRAIN_IMAGES: [TerrainImages; 21] = terrain_images![
    "../../../assets/terrain/",
    "Grass": "grass",
    "Slate": "slate",
    "Concrete": "concrete",
    "Brick": "brick",
    "Sand": "sand",
    "WoodPlanks": "woodplanks",
    "Rock": "rock",
    "Glacier": "glacier",
    "Snow": "snow",
    "Sandstone": "sandstone",
    "Mud": "mud",
    "Basalt": "basalt",
    "Ground": "ground",
    "CrackedLava": "crackedlava",
    "Asphalt": "asphalt",
    "Cobblestone": "cobblestone",
    "Ice": "ice",
    "LeafyGrass": "leafygrass",
    "Salt": "salt",
    "Limestone": "limestone",
    "Pavement": "pavement",
];

/// The images some terrain materials show on their steep faces, as `assets/terrain/sides`
/// holds them, each under its name in [`terrain::side_names`].
pub const TERRAIN_SIDES: [TerrainImages; 7] = terrain_images![
    "../../../assets/terrain/sides/",
    "grass-side": "grass",
    "sand-side": "sand",
    "glacier-side": "glacier",
    "sandstone-side": "sandstone",
    "asphalt-side": "asphalt",
    "ice-side": "ice",
    "pavement-side": "pavement",
];

/// The bytes of each of [`placewright_text::FONT_FILES`], in its order, as
/// `assets/fonts` holds them.
pub const FONTS: [&[u8]; FONT_COUNT] = {
    macro_rules! fonts {
        ($($file:literal,)*) => {
            [$(include_bytes!(concat!("../../../assets/fonts/", $file)),)*]
        };
    }
    fonts![
        "AmaticSC-Bold.ttf",
        "AmaticSC-Regular.ttf",
        "Arimo.ttf",
        "Balthazar.ttf",
        "Bangers.ttf",
        "ComicNeueAngular-Bold.ttf",
        "Creepster.ttf",
        "DenkOne.ttf",
        "Electrolize.ttf",
        "FanwoodText.ttf",
        "Fondamento.ttf",
        "FredokaOne.ttf",
        "GildaDisplay.ttf",
        "GrenzeGotisch.ttf",
        "IMFellDoublePica.ttf",
        "Inconsolata.ttf",
        "IndieFlower.ttf",
        "JosefinSans.ttf",
        "Jura.ttf",
        "Kalam-Bold.ttf",
        "Kalam-Light.ttf",
        "Kalam.ttf",
        "LuckiestGuy.ttf",
        "Merriweather-Black.ttf",
        "Merriweather-Bold.ttf",
        "Merriweather-Light.ttf",
        "Merriweather-Regular.ttf",
        "Michroma.ttf",
        "Montserrat.ttf",
        "Nobile-Bold.ttf",
        "Nobile-Medium.ttf",
        "Nobile-Regular.ttf",
        "Nunito.ttf",
        "Oswald.ttf",
        "Overpass.ttf",
        "PatrickHand.ttf",
        "PermanentMarker.ttf",
        "PressStart2P.ttf",
        "Roboto.ttf",
        "RobotoMono.ttf",
        "Sarpanch-Black.ttf",
        "Sarpanch-Bold.ttf",
        "Sarpanch-ExtraBold.ttf",
        "Sarpanch-Medium.ttf",
        "Sarpanch-SemiBold.ttf",
        "Sarpanch.ttf",
        "SourceSans3-Italic.ttf",
        "SourceSans3.ttf",
        "SpecialElite.ttf",
        "TitilliumWeb-Black.ttf",
        "TitilliumWeb-Bold.ttf",
        "TitilliumWeb-ExtraLight.ttf",
        "TitilliumWeb-Light.ttf",
        "TitilliumWeb-Regular.ttf",
        "TitilliumWeb-SemiBold.ttf",
        "WixMadeforText.ttf",
    ]
};

const FONT_COUNT: usize = placewright_text::FONT_FILES.len();

/// Our own image for one of [`REPLACEMENTS`], drawn.
fn draw(id: &str) -> Image {
    let effect = effects::all().into_iter().find(|(name, _)| *name == id);
    if let Some((_, image)) = effect {
        return image;
    }
    match id {
        GRID => placeholders::grid(),
        SPAWN => placeholders::spawn_mark(),
        SKY_SIDE => placeholders::sky(SkyFace::Front),
        SKY_UP => placeholders::sky(SkyFace::Up),
        SKY_DOWN => placeholders::sky(SkyFace::Down),
        SUN => placeholders::sun(),
        _ => placeholders::moon(),
    }
}

/// The engine's own assets: the default images under our ids, each place reference
/// they stand for as an alias, the default character's images, the default rig, the
/// default clips, the character's sounds and the fonts. The pack is compressed as small as it goes.
pub fn engine() -> Result<PackBuilder, String> {
    engine_with(Effort::Small)
}

/// [`engine`], compressing the images and the rest of the pack with the given effort. With
/// [`Effort::Bare`] it has no fonts and no images of terrain.
pub fn engine_with(effort: Effort) -> Result<PackBuilder, String> {
    let png =
        |image: &Image| image::encode_png_with(image.width(), image.height(), image.rgba(), effort);
    let mut pack = PackBuilder::new();
    pack.set_effort(effort);
    for (reference, id) in REPLACEMENTS {
        pack.add(id, Kind::Image, png(&draw(id))?);
        pack.alias(reference, id);
    }
    for (reference, id) in SHIPPED {
        pack.alias(reference, id);
    }
    let person = png(&placeholders::person())?;
    pack.add(placewright_pack::ids::PERSON, Kind::Image, person);
    let replaced = |id: &str| REPLACEMENTS.iter().any(|(_, ours)| *ours == id);
    let effects = effects::all().into_iter().filter(|(id, _)| !replaced(id));
    let worn = avatar::all().into_iter().chain(wardrobe::images());
    for (id, image) in worn.chain(effects) {
        pack.add(id, Kind::Image, png(&image)?);
    }
    for (id, image) in crate::glyphs::all() {
        pack.add(&id, Kind::Image, png(&image)?);
    }
    let is_bare = effort == Effort::Bare;
    let terrain_images = TERRAIN_IMAGES.iter().chain(&TERRAIN_SIDES);
    for images in terrain_images.filter(|_| !is_bare) {
        let name = images.name;
        pack.add(
            &terrain::image_id(name),
            Kind::Image,
            images.colour.to_vec(),
        );
        pack.add(
            &terrain::normal_id(name),
            Kind::Image,
            images.normal.to_vec(),
        );
        pack.add(
            &terrain::roughness_id(name),
            Kind::Image,
            images.roughness.to_vec(),
        );
    }
    pack.add(
        bundled::DEFAULT_RIG,
        Kind::Rig,
        bundled::RIG_TEXT.as_bytes().to_vec(),
    );
    for (id, mesh) in wardrobe::hair() {
        pack.add(id, Kind::Mesh, mesh.write());
    }
    // How round the edges of a limb and of the head are.
    for (id, rounded) in [(bundled::LIMB_CAGE, 0.1), (bundled::HEAD_CAGE, 0.6)] {
        pack.add(
            id,
            Kind::Mesh,
            placewright_mesh::plain_cage(rounded).write(),
        );
    }
    for (id, text) in bundled::CLIP_TEXTS {
        pack.add(id, Kind::Animation, text.as_bytes().to_vec());
    }
    for (id, wav) in placewright_sound::CHARACTER_SOUNDS {
        pack.add(id, Kind::Sound, wav.to_vec());
    }
    let fonts = placewright_text::FONT_FILES.iter().zip(FONTS);
    for (file, bytes) in fonts.filter(|_| !is_bare) {
        pack.add(file.id, Kind::Font, bytes.to_vec());
    }
    placewright_native::sounds::list(&mut pack);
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

/// Adds a baked place, the whole tree as its game server holds it, under
/// [`place_id`]. Its scripts are as the tree holds them: the packager compiles them
/// to bytecode first.
pub fn add_place(pack: &mut PackBuilder, place: u64, model: &mut DataModel) -> Result<(), String> {
    let bytes = placewright_replication::snapshot::write_whole(
        model,
        Some(placewright_classdata::wire::encode_other),
    )
    .map_err(|error| format!("cannot write the place: {error}"))?;
    pack.add(&place_id(place), Kind::Place, bytes);
    Ok(())
}

/// Reads a baked place, or a place view, into a new tree, as
/// `placewright_place::load` reads a place file. Nothing is connected to the tree
/// yet, and no event is left queued.
pub fn read_place(bytes: &[u8], classes: &Rc<ClassDb>) -> Result<DataModel, String> {
    placewright_replication::snapshot::read_place(
        bytes,
        classes,
        Some(placewright_classdata::wire::decode_other),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_piece_a_player_may_choose_is_there_and_hair_is_the_size_it_is_worn_at() {
        use placewright_players::appearance::own;
        let mut ids: Vec<&str> = avatar::all().into_iter().map(|(id, _)| id).collect();
        ids.extend(wardrobe::images().into_iter().map(|(id, _)| id));
        let hair = wardrobe::hair();
        ids.extend(hair.iter().map(|(id, _)| *id));
        for piece in own::PIECES {
            assert!(ids.contains(&piece.content), "{piece:?}");
        }
        for ((id, mesh), (named, size, middle)) in hair.iter().zip(own::HAIR) {
            assert_eq!(*id, named);
            let (low, high) = mesh.bounds();
            for axis in 0..3 {
                let long = high[axis] - low[axis];
                let at = (high[axis] + low[axis]) / 2.0;
                let off = (long - size[axis]).abs().max((at - middle[axis]).abs());
                assert!(off < 0.002, "{id}: {long} {at}");
            }
        }
    }

    #[test]
    fn each_font_is_the_file_its_id_names() {
        let mut fonts = placewright_text::Fonts::new();
        for (file, bytes) in placewright_text::FONT_FILES.iter().zip(FONTS) {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/fonts")
                .join(file.name);
            assert!(std::fs::read(path).unwrap() == bytes, "{}", file.name);
            fonts.supply(file.id, Rc::from(bytes)).unwrap();
        }
    }

    #[test]
    fn each_terrain_material_has_images_of_their_own_sizes() {
        let names: Vec<_> = TERRAIN_IMAGES.iter().map(|images| images.name).collect();
        let wanted: Vec<_> = terrain::material_names().collect();
        assert_eq!(names, wanted);
        let sides: Vec<_> = TERRAIN_SIDES.iter().map(|images| images.name).collect();
        assert_eq!(sides, terrain::side_names().collect::<Vec<_>>());
        for images in TERRAIN_IMAGES.iter().chain(&TERRAIN_SIDES) {
            let name = images.name;
            for (bytes, side) in [
                (images.colour, 512),
                (images.normal, 256),
                (images.roughness, 256),
            ] {
                let image = image::decode_png(bytes).unwrap();
                assert_eq!((image.width, image.height), (side, side), "{name}");
            }
            // A normal map's normals point out of the face.
            let normal = image::decode_png(images.normal).unwrap();
            let out =
                normal.rgba.chunks(4).map(|p| f64::from(p[2])).sum::<f64>() / f64::from(256 * 256);
            assert!(out > 200.0, "{name}: {out}");
        }
    }
}
