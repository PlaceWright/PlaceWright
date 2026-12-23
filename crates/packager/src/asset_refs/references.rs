//! Asset references: reading one, what kind of asset it is, and what stands for it in
//! a pack.
//!
//! A reference to one of Roblox's defaults is never fetched: it is mapped by an
//! `alias` line to the engine's own original. A reference by id to anything else is an
//! asset the developer supplies or downloads; see [`crate::asset_refs::assets`].

use std::fmt;

use placewright_assets::content::REPLACEMENTS;

use crate::asset_refs::ids::{self, Sure};

/// What stands for a reference in a pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// One of the engine's own assets, by its id.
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
        })
    }
}

/// The beginnings of a reference to an asset, compared without case.
const SCHEMES: [&str; 4] = ["rbxassetid://", "rbxasset://", "rbxthumb://", "rbxhttp://"];

/// The fonts Studio ships, which a place names by path.
const FONTS: &str = "rbxasset://fonts/";

/// `text` after `prefix`, compared without case.
fn after<'t>(text: &'t str, prefix: &str) -> Option<&'t str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

/// The path and query of a URL on `roblox.com` or a host under it that names an
/// asset, as `www.roblox.com/asset/?id=1` and `assetdelivery.roblox.com/v1/asset?id=1`.
fn asset_url(text: &str) -> Option<&str> {
    let rest = after(text, "https://").or_else(|| after(text, "http://"))?;
    let slash = rest.find('/')?;
    let host = rest[..slash].to_ascii_lowercase();
    let path = &rest[slash..];
    let theirs = host == "roblox.com" || host.ends_with(".roblox.com");
    let names_asset = path
        .split(['?', '#'])
        .next()?
        .split('/')
        .any(|part| part.eq_ignore_ascii_case("asset"));
    (theirs && names_asset).then_some(path)
}

/// Whether a text is a reference to an asset.
pub fn is_reference(text: &str) -> bool {
    let text = text.trim();
    SCHEMES.iter().any(|scheme| after(text, scheme).is_some()) || asset_url(text).is_some()
}

/// The digits a text starts with, if any.
fn leading_digits(text: &str) -> Option<&str> {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    (end > 0).then(|| &text[..end])
}

/// The digits of the id a reference names.
fn id_digits(text: &str) -> Option<&str> {
    if let Some(rest) = after(text, "rbxassetid://") {
        return leading_digits(rest);
    }
    let (_, query) = asset_url(text)?.split_once('?')?;
    query
        .split(['&', '#'])
        .find_map(|pair| leading_digits(after(pair, "id=")?))
}

/// The asset id a reference names. `None` for one that names no id: a file Studio
/// ships, or a thumbnail, which is a picture of an asset and not the asset; and for a
/// number that [cannot be one](ids::check).
pub fn asset_id(reference: &str) -> Option<u64> {
    ids::check(id_digits(reference.trim())?, Sure::Meant).ok()
}

/// The digits of the id in a reference or in the address of an asset's page, as
/// `create.roblox.com/store/asset/123/A-Name`.
pub(crate) fn id_text(text: &str) -> Option<&str> {
    if let Some(digits) = id_digits(text) {
        return Some(digits);
    }
    let rest = after(text, "https://").or_else(|| after(text, "http://"))?;
    let (host, path) = rest.split_once('/')?;
    let host = host.to_ascii_lowercase();
    if host != "roblox.com" && !host.ends_with(".roblox.com") {
        return None;
    }
    const PAGES: [&str; 5] = ["asset", "library", "catalog", "store", "marketplace"];
    let mut parts = path.split(['/', '?', '#']);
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

/// Where a reference in a text may start: at `rbx` or `http`.
pub(crate) fn starts(text: &str) -> impl Iterator<Item = usize> + '_ {
    let bytes = text.as_bytes();
    (0..bytes.len()).filter(|&at| {
        let starts = |word: &[u8]| {
            bytes
                .get(at..at + word.len())
                .is_some_and(|run| run.eq_ignore_ascii_case(word))
        };
        (at == 0 || !bytes[at - 1].is_ascii_alphanumeric()) && (starts(b"rbx") || starts(b"http"))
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

/// The reference an id is written as.
pub fn reference_to(id: u64) -> String {
    format!("rbxassetid://{id}")
}

/// What stands for a reference.
pub fn resolve(reference: &str) -> Resolution {
    let trimmed = reference.trim();
    let id = asset_id(trimmed);
    let same = |from: &str| from == trimmed || (id.is_some() && asset_id(from) == id);
    if let Some((_, ours)) = REPLACEMENTS.iter().find(|(from, _)| same(from)) {
        return Resolution::Replaced(ours);
    }
    if after(trimmed, FONTS).is_some() {
        return Resolution::NotNeeded("a font, and the engine has its own for it");
    }
    Resolution::Unresolved
}

/// What kind of asset a property holds, where its name says: `class` is its
/// instance's, when that is known. A property that takes `Content` is known by the
/// name of the older one it replaced: `TextureContent` as `Texture`.
pub fn kind_of(class: Option<&str>, property: &str) -> Option<AssetKind> {
    let name = property.strip_suffix("Content").unwrap_or(property);
    Some(match name {
        "SoundId" | "Audio" => AssetKind::Sound,
        "AnimationId" => AssetKind::Animation,
        "MeshId" | "Mesh" | "CageMeshId" | "ReferenceMeshId" => AssetKind::Mesh,
        "Texture" | "TextureId" | "TextureID" | "Image" | "HoverImage" | "PressedImage"
        | "Graphic" | "ShirtTemplate" | "PantsTemplate" | "ColorMap" | "NormalMap"
        | "MetalnessMap" | "RoughnessMap" | "EmissiveMask" | "BottomImage" | "MidImage"
        | "TopImage" | "Icon" | "MouseIcon" => AssetKind::Image,
        "FontFace" => AssetKind::Font,
        "Video" => AssetKind::Video,
        "AssetId" => match class? {
            "AudioPlayer" => AssetKind::Sound,
            "UnionOperation" | "NegateOperation" | "IntersectOperation" | "PartOperation" => {
                AssetKind::Mesh
            }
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
    fn the_ways_of_writing_an_id_name_one_asset() {
        for text in [
            "rbxassetid://123",
            " rbxassetid://0123 ",
            "http://www.roblox.com/asset/?id=123",
            "https://roblox.com/asset?version=2&ID=123",
            "https://assetdelivery.roblox.com/v1/asset/?id=123&x=1",
        ] {
            assert_eq!(asset_id(text), Some(123), "{text}");
        }
        for text in [
            "rbxassetid://",
            "rbxassetid://0",
            "rbxassetid://1000000000000000",
            "rbxasset://textures/a.png",
            "rbxthumb://type=Asset&id=123&w=150&h=150",
            "https://example.com/asset/?id=123",
            "123",
        ] {
            assert_eq!(asset_id(text), None, "{text}");
        }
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
        assert_eq!(resolve("rbxassetid://1"), Resolution::Unresolved);
        assert!(matches!(
            resolve("rbxasset://fonts/families/BuilderSans.json"),
            Resolution::NotNeeded(_)
        ));
    }

    #[test]
    fn a_property_tells_its_assets_kind() {
        assert_eq!(kind_of(None, "TextureContent"), Some(AssetKind::Image));
        assert_eq!(kind_of(None, "SkyboxBackContent"), Some(AssetKind::Image));
        assert_eq!(kind_of(None, "SoundId"), Some(AssetKind::Sound));
        assert_eq!(kind_of(None, "MeshContent"), Some(AssetKind::Mesh));
        assert_eq!(
            kind_of(Some("AudioPlayer"), "AssetId"),
            Some(AssetKind::Sound)
        );
        assert_eq!(kind_of(None, "AssetId"), None);
        assert_eq!(kind_of(Some("StringValue"), "Value"), None);
    }
}
