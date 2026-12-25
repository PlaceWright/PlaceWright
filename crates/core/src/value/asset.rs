//! Which texts name an asset, and the id one names. Every way Roblox's documentation
//! writes a reference is read here, so that all of them name one asset.

/// The largest id taken: 15 digits. The public API holds an asset's id in 64 bits, but
/// a script holds it as a Luau number, which is exact only to 2^53, about 9.0e15.
pub const LARGEST_ID: u64 = 999_999_999_999_999;

/// The beginnings of a reference to an asset, compared without case.
const SCHEMES: [&str; 5] = [
    "rbxassetid://",
    "rbxasset://",
    "rbxgameasset://",
    "rbxthumb://",
    "rbxhttp://",
];

/// `text` after `prefix`, compared without case.
pub fn after<'t>(text: &'t str, prefix: &str) -> Option<&'t str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

/// The path and query of a URL on `roblox.com` or a host under it, from its first
/// slash. `None` for any other text, and for a URL with no path.
pub fn site_path(text: &str) -> Option<&str> {
    let rest = after(text, "https://").or_else(|| after(text, "http://"))?;
    let slash = rest.find('/')?;
    let host = rest[..slash].to_ascii_lowercase();
    let theirs = host == "roblox.com" || host.ends_with(".roblox.com");
    theirs.then_some(&rest[slash..])
}

/// The path and query of a URL there that names an asset, as
/// `www.roblox.com/asset/?id=1` and `assetdelivery.roblox.com/v1/asset?id=1`.
fn asset_url(text: &str) -> Option<&str> {
    let path = site_path(text)?;
    let names_asset = path
        .split(['?', '#'])
        .next()?
        .split('/')
        .any(|part| part.eq_ignore_ascii_case("asset"));
    names_asset.then_some(path)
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

/// The digits of the id a reference names, whether or not they can be one.
pub fn id_digits(text: &str) -> Option<&str> {
    if let Some(rest) = after(text, "rbxassetid://") {
        return leading_digits(rest);
    }
    let (_, query) = asset_url(text)?.split_once('?')?;
    query
        .split(['&', '#'])
        .find_map(|pair| leading_digits(after(pair, "id=")?))
}

/// The asset id a reference names. `None` for one that names no id: a file Studio
/// ships, or a thumbnail, which is a picture of an asset and not the asset; and for 0
/// or a number above [`LARGEST_ID`], which no asset has.
pub fn asset_id(reference: &str) -> Option<u64> {
    let id = id_digits(reference.trim())?.parse().ok()?;
    (1..=LARGEST_ID).contains(&id).then_some(id)
}

/// The reference an id is written as.
pub fn reference_to(id: u64) -> String {
    format!("rbxassetid://{id}")
}

/// Every way a place file is known to write the reference to an id.
pub fn references_to(id: u64) -> [String; 3] {
    [
        reference_to(id),
        format!("http://www.roblox.com/asset/?id={id}"),
        format!("https://www.roblox.com/asset/?id={id}"),
    ]
}

/// The one name an asset is kept under, however it is written: `rbxassetid://123` for
/// a reference that names an id, and any other text without the space round it.
pub fn canonical(reference: &str) -> String {
    match asset_id(reference) {
        Some(id) => reference_to(id),
        None => reference.trim().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ways_of_writing_an_id_name_one_asset() {
        for text in [
            "rbxassetid://123",
            " RBXASSETID://0123 ",
            "http://www.roblox.com/asset/?id=123",
            "https://roblox.com/asset?version=2&ID=123",
            "https://assetdelivery.roblox.com/v1/asset/?id=123&x=1",
        ] {
            assert!(is_reference(text), "{text}");
            assert_eq!(asset_id(text), Some(123), "{text}");
            assert_eq!(canonical(text), "rbxassetid://123", "{text}");
        }
    }

    #[test]
    fn a_text_that_names_no_id_is_kept_as_it_is() {
        for text in [
            "rbxassetid://",
            "rbxassetid://0",
            "rbxassetid://1000000000000000",
            "rbxassetid://99999999999999999999999",
            "rbxasset://textures/a.png",
            "rbxthumb://type=Asset&id=123&w=150&h=150",
            "https://example.com/asset/?id=123",
            "https://notroblox.com/asset/?id=123",
            "placewright://animations/walk",
            "123",
            "é",
            "",
        ] {
            assert_eq!(asset_id(text), None, "{text}");
            assert_eq!(canonical(&format!(" {text} ")), text, "{text}");
        }
        assert!(is_reference("RBXASSET://textures/a.png"));
        assert!(is_reference("rbxgameasset://Images/My Potion"));
        assert!(!is_reference("https://example.com/asset"));
    }
}
