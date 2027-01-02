//! Which texts name an asset, and the id one names. Every way Roblox's documentation
//! writes a reference is read here, so that all of them name one asset.

/// The largest id taken: 15 digits. The public API holds an asset's id in 64 bits, but
/// a script holds it as a Luau number, which is exact only to 2^53, about 9.0e15.
pub const LARGEST_ID: u64 = 999_999_999_999_999;

/// What a reference to a file of the project's own assets folder starts with, before the
/// file's path there: `asset://images/door.png`.
pub const PROJECT: &str = "asset://";

/// The beginnings of a reference to an asset, compared without case.
const SCHEMES: [&str; 6] = [
    PROJECT,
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

/// The path a reference to a file of the assets folder gives, as written: whether any file
/// can have it is for [`wrong_path`] to say. `None` for any other reference.
pub fn project_path(reference: &str) -> Option<&str> {
    after(reference.trim(), PROJECT)
}

/// The reference a file of the assets folder is named by, from its path there.
pub fn reference_to_path(path: &str) -> String {
    format!("{PROJECT}{path}")
}

/// Why no file of the assets folder can be named by this path, if none can. What is taken is
/// a name every system can have: a path is the same file on each of them, and never leads
/// out of the folder.
pub fn wrong_path(path: &str) -> Option<&'static str> {
    /// The names Windows keeps for its devices, whatever follows a dot.
    const DEVICES: [&str; 22] = [
        "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
        "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
    ];
    if path.is_empty() {
        return Some("it names no file");
    }
    if path.contains('\\') {
        return Some("the parts of a path have `/` between them, not `\\`");
    }
    if path.contains(|c: char| c.is_control() || ":*?\"<>|".contains(c)) {
        return Some("a path has none of `: * ? \" < > |` in it");
    }
    for part in path.split('/') {
        if part.is_empty() {
            return Some("a part of the path is empty");
        }
        if part == "." || part == ".." {
            return Some("a path goes down from the assets folder, with no `.` or `..` in it");
        }
        if part.starts_with('.') {
            return Some("a name that starts with a dot is of a hidden file");
        }
        if part.ends_with('.') || part.trim() != part {
            return Some("a name neither starts nor ends with a space, nor ends with a dot");
        }
        let stem = part.split('.').next().unwrap_or(part).trim_end();
        if DEVICES.iter().any(|name| stem.eq_ignore_ascii_case(name)) {
            return Some("Windows keeps the name for a device");
        }
    }
    None
}

/// The one name an asset is kept under, however it is written: `rbxassetid://123` for
/// a reference that names an id, `asset://` and the path for a file of the project, and any
/// other text without the space round it.
pub fn canonical(reference: &str) -> String {
    match (asset_id(reference), project_path(reference)) {
        (Some(id), _) => reference_to(id),
        (None, Some(path)) => reference_to_path(path),
        (None, None) => reference.trim().to_owned(),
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

    #[test]
    fn a_path_is_kept_as_written_and_none_leads_out() {
        assert!(is_reference(" ASSET://images/Door one.png "));
        assert_eq!(
            canonical(" ASSET://images/Door one.png "),
            "asset://images/Door one.png"
        );
        assert_eq!(project_path("asset://a.png"), Some("a.png"));
        assert_eq!(project_path("rbxassetid://1"), None);
        assert_eq!(asset_id("asset://123.png"), None);
        for path in [
            "a",
            "a.png",
            "images/door (2).png",
            "é/ü.png",
            "50%25.png",
            "a..b.png",
        ] {
            assert_eq!(wrong_path(path), None, "{path}");
        }
        for path in [
            "",
            "/a.png",
            "a/",
            "a//b",
            "../a.png",
            "a/../../b",
            "./a",
            "..",
            "a\\b.png",
            "C:/a.png",
            "C:a.png",
            "//host/a.png",
            "a\n.png",
            "a?.png",
            "a*",
            ".hidden",
            "a/.git/x",
            "a.",
            "a /b",
            " a",
            "nul",
            "images/CON.png",
            "com1.x.png",
        ] {
            assert!(wrong_path(path).is_some(), "{path}");
        }
    }
}
