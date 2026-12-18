//! Asset references, and what stands for each in a pack.
//!
//! A reference to one of Roblox's defaults is never fetched: it is mapped by an
//! `alias` line to the engine's own original. Anything else would be the developer's
//! own asset, which is fetched once asset downloads are built; until then it is
//! reported as unresolved.

use placewright_assets::content::REPLACEMENTS;

/// What stands for a reference in a pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// One of the engine's own assets, by its id.
    Replaced(&'static str),
    /// Nothing, and nothing is needed, for the reason given.
    NotNeeded(&'static str),
    /// Nothing: it shows as missing.
    Unresolved,
}

/// The beginnings of a reference to an asset, compared without case.
const SCHEMES: [&str; 4] = ["rbxassetid://", "rbxasset://", "rbxthumb://", "rbxhttp://"];

/// The fonts Studio ships, which a place names by path.
const FONTS: &str = "rbxasset://fonts/";

/// Whether a property's text is a reference to an asset.
pub fn is_reference(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    SCHEMES.iter().any(|scheme| lower.starts_with(scheme))
        || ((lower.starts_with("http://") || lower.starts_with("https://"))
            && lower.contains("roblox.com/asset"))
}

/// What stands for a reference.
pub fn resolve(reference: &str) -> Resolution {
    let trimmed = reference.trim();
    if let Some((_, id)) = REPLACEMENTS.iter().find(|(from, _)| *from == trimmed) {
        return Resolution::Replaced(id);
    }
    if trimmed.to_ascii_lowercase().starts_with(FONTS) {
        return Resolution::NotNeeded("a font, and the engine draws no text yet");
    }
    Resolution::Unresolved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_are_told_from_other_text() {
        assert!(is_reference("rbxassetid://6444884337"));
        assert!(is_reference("RBXASSET://textures/SpawnLocation.png"));
        assert!(is_reference("http://www.roblox.com/asset/?id=1"));
        assert!(!is_reference("Baseplate"));
        assert!(!is_reference("https://example.com/asset"));
    }

    #[test]
    fn the_defaults_map_to_our_originals() {
        assert_eq!(
            resolve("rbxassetid://6444884337"),
            Resolution::Replaced("placewright://sky/side")
        );
        assert_eq!(resolve("rbxassetid://1"), Resolution::Unresolved);
        assert!(matches!(
            resolve("rbxasset://fonts/families/BuilderSans.json"),
            Resolution::NotNeeded(_)
        ));
    }
}
