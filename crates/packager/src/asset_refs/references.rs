//! Asset references: reading one, what kind of asset it is, and what stands for it in
//! a pack.
//!
//! A reference to one of Roblox's defaults is never fetched: it is mapped by an
//! `alias` line to the engine's own original. A reference by id to anything else is an
//! asset the developer supplies or downloads; see [`crate::asset_refs::assets`].

use std::fmt;

use placewright_assets::content::{REPLACEMENTS, SHIPPED};
use placewright_core::value::asset::{after, id_digits, project_path, site_path, PROJECT};
use placewright_pack::ids::{Thumbnail, PERSON};
use placewright_rig::bundled;

use crate::asset_refs::defaults;

pub use placewright_core::value::asset::{asset_id, is_reference, reference_to};

/// What stands for a reference in a pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// One of the engine's own assets, or one of the [defaults library](defaults), by its
    /// id.
    Replaced(&'static str),
    /// Nothing, and nothing is needed, for the reason given.
    NotNeeded(&'static str),
    /// Nothing of the engine's own: it shows as missing unless the project has a file
    /// for it.
    Unresolved,
}

/// What an asset is, as the property or the call that names it tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AssetKind {
    Image,
    Sound,
    Mesh,
    Animation,
    Font,
    Video,
    /// A model, as `InsertService:LoadAsset` loads.
    Model,
    /// A published module, as `require` with an id loads.
    Module,
    /// The parts a union is made of, which the packager makes its mesh of.
    Union,
    /// What a `HumanoidDescription` names to wear: a model with the clothing or the face
    /// in it, or the image itself.
    Clothing,
}

impl fmt::Display for AssetKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            AssetKind::Image => "image",
            AssetKind::Sound => "sound",
            AssetKind::Mesh => "mesh",
            AssetKind::Animation => "animation",
            AssetKind::Font => "font",
            AssetKind::Video => "video",
            AssetKind::Model => "model",
            AssetKind::Module => "module",
            AssetKind::Union => "union",
            AssetKind::Clothing => "clothing",
        })
    }
}

/// The fonts Studio ships, which a place names by path.
const FONTS: &str = "rbxasset://fonts/";

/// The digits of the id in a reference or in the address of an asset's page, as
/// `create.roblox.com/store/asset/123/A-Name`.
pub(crate) fn id_text(text: &str) -> Option<&str> {
    if let Some(digits) = id_digits(text) {
        return Some(digits);
    }
    const PAGES: [&str; 5] = ["asset", "library", "catalog", "store", "marketplace"];
    let mut parts = site_path(text)?.split(['/', '?', '#']);
    parts.find(|part| PAGES.iter().any(|page| part.eq_ignore_ascii_case(page)))?;
    parts.find(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// Where the reference starts that a text ends in the middle of, just before its id, as
/// `Playing rbxassetid://` and `http://www.roblox.com/asset/?id=`.
pub(crate) fn open_end(text: &str) -> Option<usize> {
    let start = starts(text).last()?;
    let reference = &text[start..];
    let lower = reference.to_ascii_lowercase();
    let open = lower == "rbxassetid://" || (lower.ends_with("id=") && is_reference(reference));
    open.then_some(start)
}

/// Whether a text names an asset of the game by its name, `rbxgameasset://Images/My Potion`.
pub(crate) fn is_by_name(text: &str) -> bool {
    after(text, "rbxgameasset://").is_some()
}

/// Whether a text names a file Roblox ships with its programs, `rbxasset://textures/face.png`.
pub(crate) fn is_shipped(text: &str) -> bool {
    after(text, "rbxasset://").is_some()
}

/// Whether a text names a file of the assets folder by its path, `asset://images/door.png`.
pub(crate) fn is_by_path(text: &str) -> bool {
    project_path(text).is_some()
}

/// Where a reference in a text may start: at `rbx`, `http` or `asset://`.
pub(crate) fn starts(text: &str) -> impl Iterator<Item = usize> + '_ {
    let bytes = text.as_bytes();
    (0..bytes.len()).filter(|&at| {
        let starts = |word: &[u8]| {
            bytes
                .get(at..at + word.len())
                .is_some_and(|run| run.eq_ignore_ascii_case(word))
        };
        (at == 0 || !bytes[at - 1].is_ascii_alphanumeric())
            && (starts(b"rbx") || starts(b"http") || starts(PROJECT.as_bytes()))
    })
}

/// How long the mark `string.format` puts a number or a text in place of is, if a text
/// starts with one: `%d`, `%s`, `%.0f`, `%*`.
pub(crate) fn format_mark(text: &str) -> Option<usize> {
    let rest = text.strip_prefix('%')?;
    let options = rest
        .find(|c: char| !(c.is_ascii_digit() || ".-+ #".contains(c)))
        .unwrap_or(rest.len());
    rest[options..]
        .starts_with(['d', 'i', 'u', 's', 'f', 'g', '*'])
        .then_some(options + 2)
}

/// What the engine makes itself where a place names one of Roblox's, by the reference and
/// what is said of it.
const NOT_NEEDED: [(&str, &str); 5] = [
    ("rbxasset://textures/ui/Scroll/scroll-bottom.png", OWN_BARS),
    ("rbxasset://textures/ui/Scroll/scroll-middle.png", OWN_BARS),
    ("rbxasset://textures/ui/Scroll/scroll-top.png", OWN_BARS),
    ("rbxassetid://114817445425875", OWN_PARTICLES),
    ("rbxassetid://136564188360271", OWN_PARTICLES),
];
const OWN_BARS: &str = "the usual scroll bar, which the engine draws itself";
const OWN_PARTICLES: &str = "a particle's usual detail, which the engine does not draw";

/// What stands for a reference.
pub fn resolve(reference: &str) -> Resolution {
    let trimmed = reference.trim();
    let id = asset_id(trimmed);
    let shipped = defaults::key(trimmed);
    let same = |from: &str| {
        from == trimmed
            || (id.is_some() && asset_id(from) == id)
            || (shipped.is_some() && defaults::key(from) == shipped)
    };
    // Asset 0 is how a place writes that there is none.
    if id_digits(trimmed).is_some_and(|digits| digits.bytes().all(|b| b == b'0')) {
        return Resolution::NotNeeded("asset 0, which stands for no asset");
    }
    if let Some((_, ours)) = SHIPPED.iter().find(|(from, _)| same(from)) {
        return Resolution::Replaced(ours);
    }
    if let Some((_, why)) = NOT_NEEDED.iter().find(|(from, _)| same(from)) {
        return Resolution::NotNeeded(why);
    }
    let person = Thumbnail::read(trimmed).and_then(|thumbnail| thumbnail.stands_for());
    if person.as_deref() == Some(PERSON) {
        return Resolution::Replaced(PERSON);
    }
    if let Some((_, ours)) = REPLACEMENTS.iter().find(|(from, _)| same(from)) {
        return Resolution::Replaced(ours);
    }
    if let Some(ours) = bundled::replacement(trimmed) {
        return Resolution::Replaced(ours);
    }
    // Roblox keeps a few meshes beside its fonts. Those are the game's to give.
    let mesh = || trimmed.to_ascii_lowercase().ends_with(".mesh");
    if after(trimmed, FONTS).is_some() && !mesh() {
        return Resolution::NotNeeded("a font, and the engine has its own for it");
    }
    if let Some(original) = defaults::stands_for(trimmed) {
        return Resolution::Replaced(original.id);
    }
    Resolution::Unresolved
}

/// The classes of a union, whose `Content` names the asset that holds its parts.
const UNIONS: [&str; 4] = [
    "UnionOperation",
    "NegateOperation",
    "IntersectOperation",
    "PartOperation",
];

/// The properties whose reference the game has no use for: what is made from others that
/// are named one by one, the package a copy in the place came from, a script's old link
/// to a source kept elsewhere, and what only Studio shows.
pub fn is_unused(property: &str) -> bool {
    let name = property.strip_suffix("Content").unwrap_or(property);
    matches!(
        name,
        "TexturePack"
            | "Package"
            | "PackageId"
            | "PackageIdSerialize"
            | "PackageContentSerialize"
            | "LinkedSource"
            | "ExplorerIcon"
            | "TemporaryCageMesh"
            | "TemporaryCageMeshId"
            | "TemporaryReferenceMesh"
            | "TemporaryReferenceId"
            | "HSR"
            | "HSRAssetId"
    )
}

/// What a property that holds an id by its number, or a list of them, names. `class` is
/// its instance's; without it, only names nothing else has are known.
pub fn id_kind_of(class: Option<&str>, property: &str) -> Option<AssetKind> {
    let described = class == Some("HumanoidDescription");
    Some(match property {
        "HatAccessory" | "HairAccessory" | "FaceAccessory" | "NeckAccessory"
        | "ShouldersAccessory" | "FrontAccessory" | "BackAccessory" | "WaistAccessory" => {
            AssetKind::Model
        }
        "GraphicTShirt" => AssetKind::Clothing,
        "ClimbAnimation" | "FallAnimation" | "IdleAnimation" | "JumpAnimation"
        | "MoodAnimation" | "RunAnimation" | "SwimAnimation" | "WalkAnimation" => {
            AssetKind::Animation
        }
        "Shirt" | "Pants" | "Face" if described => AssetKind::Clothing,
        "Head" | "Torso" | "LeftArm" | "RightArm" | "LeftLeg" | "RightLeg" if described => {
            AssetKind::Model
        }
        "AssetId" => match class? {
            "AccessoryDescription" | "BodyPartDescription" => AssetKind::Model,
            "MakeupDescription" => AssetKind::Clothing,
            _ => return None,
        },
        "MeshId" if class == Some("CharacterMesh") => AssetKind::Mesh,
        "BaseTextureId" | "OverlayTextureId" => AssetKind::Image,
        _ => return None,
    })
}

/// What kind of asset a property holds, where its name says: `class` is its
/// instance's, when that is known. A property that takes `Content` is known by the
/// name of the older one it replaced: `TextureContent` as `Texture`.
pub fn kind_of(class: Option<&str>, property: &str) -> Option<AssetKind> {
    if property == "Content" && class.is_some_and(|class| UNIONS.contains(&class)) {
        return Some(AssetKind::Union);
    }
    let name = property.strip_suffix("Content").unwrap_or(property);
    Some(match name {
        "SoundId" | "Audio" => AssetKind::Sound,
        "Asset" if class == Some("AudioPlayer") => AssetKind::Sound,
        "AnimationId" | "Animation" => AssetKind::Animation,
        "MeshId" | "Mesh" | "CageMesh" | "CageMeshId" | "ReferenceMesh" | "ReferenceMeshId"
        | "ReferenceCageMesh" => AssetKind::Mesh,
        "Texture"
        | "TextureId"
        | "TextureID"
        | "Image"
        | "HoverImage"
        | "PressedImage"
        | "Graphic"
        | "ShirtTemplate"
        | "PantsTemplate"
        | "ColorMap"
        | "NormalMap"
        | "MetalnessMap"
        | "RoughnessMap"
        | "EmissiveMask"
        | "BottomImage"
        | "MidImage"
        | "TopImage"
        | "Icon"
        | "MouseIcon"
        | "UniformScale"
        | "NonUniformScale"
        | "RotateUniformScale"
        | "ColorLut"
        | "Detail"
        | "Warp"
        | "CursorIcon"
        | "ActivatedCursorIcon"
        | "DisplayImage"
        | "FallbackImage"
        | "RewardImage"
        | "BaseTexture"
        | "OverlayTexture"
        | "Outfit1"
        | "Outfit2"
        | "CameraButtonIcon" => AssetKind::Image,
        "FontFace" => AssetKind::Font,
        "Video" => AssetKind::Video,
        "AssetId" => match class? {
            "AudioPlayer" => AssetKind::Sound,
            class if UNIONS.contains(&class) => AssetKind::Union,
            _ => return None,
        },
        _ if ["Skybox", "SunTexture", "MoonTexture"]
            .iter()
            .any(|start| name.starts_with(start)) =>
        {
            AssetKind::Image
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_are_told_from_other_text() {
        assert!(is_reference("rbxassetid://6444884337"));
        assert!(is_reference("RBXASSET://textures/SpawnLocation.png"));
        assert!(is_reference("http://www.roblox.com/asset/?id=1"));
        assert!(is_reference(
            "https://assetdelivery.roblox.com/v1/asset?id=1"
        ));
        assert!(!is_reference("Baseplate"));
        assert!(!is_reference("https://example.com/asset"));
        assert!(!is_reference("https://example.com/?at=roblox.com/asset"));
        assert!(!is_reference("https://notroblox.com/asset/?id=1"));
        assert!(!is_reference("é"));
    }

    #[test]
    fn a_text_that_ends_before_its_id_is_told() {
        for (text, start) in [
            ("rbxassetid://", Some(0)),
            ("Playing RBXASSETID://", Some(8)),
            ("http://www.roblox.com/asset/?id=", Some(0)),
            ("rbxthumb://type=Asset&id=", Some(0)),
            ("rbxassetid://5", None),
            ("rbxassetid://5 rbxassetid://", Some(15)),
            ("https://example.com/?id=", None),
            ("rbxasset://", None),
            ("", None),
        ] {
            assert_eq!(open_end(text), start, "{text}");
        }
        for (text, length) in [
            ("%d", Some(2)),
            ("%.0f&w=1", Some(4)),
            ("%", None),
            ("d", None),
        ] {
            assert_eq!(format_mark(text), length, "{text}");
        }
    }

    #[test]
    fn the_defaults_map_to_our_originals() {
        for text in [
            "rbxassetid://6444884337",
            "http://www.roblox.com/asset/?id=6444884337",
        ] {
            assert_eq!(
                resolve(text),
                Resolution::Replaced("placewright://sky/side")
            );
        }
        assert_eq!(
            resolve("rbxassetid://507771019"),
            Resolution::Replaced("placewright://animations/dance")
        );
        assert_eq!(resolve("rbxassetid://1"), Resolution::Unresolved);
        for (shipped, ours) in [
            ("RBXASSET://textures/face.png", "placewright://avatar/face"),
            ("rbxasset://sky/moon.jpg", "placewright://sky/moon"),
            (
                "rbxthumb://type=AvatarHeadShot&id=1&w=48&h=48",
                "placewright://thumbnails/person",
            ),
        ] {
            assert_eq!(resolve(shipped), Resolution::Replaced(ours), "{shipped}");
        }
        assert!(matches!(
            resolve("rbxassetid://136564188360271"),
            Resolution::NotNeeded(_)
        ));
        assert!(matches!(
            resolve("rbxasset://fonts/families/BuilderSans.json"),
            Resolution::NotNeeded(_)
        ));
        for mesh in ["rbxasset://fonts/pawn.mesh", "rbxasset://fonts/Pawn.MESH"] {
            assert_eq!(resolve(mesh), Resolution::Unresolved, "{mesh}");
        }
    }

    #[test]
    fn a_property_tells_its_assets_kind() {
        assert_eq!(kind_of(None, "TextureContent"), Some(AssetKind::Image));
        assert_eq!(kind_of(None, "SkyboxBackContent"), Some(AssetKind::Image));
        assert_eq!(kind_of(None, "SoundId"), Some(AssetKind::Sound));
        assert_eq!(kind_of(None, "MeshContent"), Some(AssetKind::Mesh));
        assert_eq!(kind_of(None, "CageMeshContent"), Some(AssetKind::Mesh));
        assert_eq!(kind_of(None, "ReferenceMeshContent"), Some(AssetKind::Mesh));
        assert_eq!(kind_of(None, "UniformScaleContent"), Some(AssetKind::Image));
        assert_eq!(
            kind_of(Some("AudioPlayer"), "AssetId"),
            Some(AssetKind::Sound)
        );
        assert_eq!(kind_of(None, "AssetId"), None);
        assert_eq!(kind_of(Some("StringValue"), "Value"), None);
        let described = Some("HumanoidDescription");
        assert_eq!(id_kind_of(described, "Shirt"), Some(AssetKind::Clothing));
        assert_eq!(id_kind_of(described, "Head"), Some(AssetKind::Model));
        // Any script may keep a `Head` of its own.
        assert_eq!(id_kind_of(None, "Head"), None);
        assert_eq!(id_kind_of(None, "HatAccessory"), Some(AssetKind::Model));
        assert_eq!(id_kind_of(described, "Height"), None);
        assert!(is_unused("TexturePackContent") && !is_unused("TextureContent"));
    }
}
