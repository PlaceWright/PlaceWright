//! The content ids of a game's own pieces of a pack, which one crate writes and
//! another reads: its places, its icon and its assets.

/// What every content id of the engine's and of a packaged game starts with.
pub const SCHEME: &str = "placewright://";

/// The reference a pack's start place is read under, whatever its id: an alias of
/// [`place`] of the place players start in.
pub const START_PLACE: &str = "placewright://places/start";

/// The reference the start place's view is read under: an alias of its
/// [`place_view`].
pub const START_VIEW: &str = "placewright://places/start/view";

/// The game's icon, a PNG, where its project gives one. Both sides' packs carry it: the
/// client's for its window, the server's for its admin panel.
pub const GAME_ICON: &str = "placewright://game/icon";

/// The list of how long each sound of the game is, which a server's pack has in place of
/// the sounds.
pub const SOUND_LENGTHS: &str = "placewright://sounds/lengths";

/// What the game says of its assets, bundles, places and people, which both sides hold.
pub const DETAILS: &str = "placewright://game/details";

/// The content id of a baked place: the whole place as its game server holds it.
pub fn place(place: u64) -> String {
    format!("{SCHEME}places/{place}")
}

/// The content id of a place as a client is first told of it.
pub fn place_view(place: u64) -> String {
    format!("{SCHEME}places/{place}/view")
}

/// The content id of an asset of the game's own, by its number.
pub fn asset(id: u64) -> String {
    format!("{SCHEME}assets/{id}")
}

/// The content id of a model of the game's own, by its asset's number. It has one beside
/// [`asset`]'s, as an animation is a model file too, and may be loaded as one.
pub fn model(id: u64) -> String {
    format!("{SCHEME}models/{id}")
}

/// The content id of a file that stands for a reference which names no asset id, by that
/// reference in the form it is looked for in.
pub fn named(reference: &str) -> String {
    let hash = crate::Hash::of(reference.as_bytes()).to_string();
    format!("{SCHEME}named/{}", &hash[..32])
}

/// A reference to a file of the project's own, as its alias is written: with its scheme in
/// small letters.
pub(crate) fn of_project(reference: &str) -> Option<String> {
    const SCHEME: &str = "asset://";
    let start = reference.get(..SCHEME.len())?;
    start
        .eq_ignore_ascii_case(SCHEME)
        .then(|| format!("{SCHEME}{}", &reference[SCHEME.len()..]))
}

/// What the packager makes of an asset beside the asset itself, so that a player need not
/// make it each time it loads. It is asked for by the asset's id with the form's suffix;
/// see [`Loader::request`](crate::Loader::request).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Form {
    /// An image or a mesh as the renderer takes it.
    Drawn,
    /// The hulls a mesh collides as.
    Hulls,
}

impl Form {
    fn suffix(self) -> &'static str {
        match self {
            Form::Drawn => "#drawn",
            Form::Hulls => "#hulls",
        }
    }

    /// The id of this form of the asset `id`.
    pub fn of(self, id: &str) -> String {
        format!("{id}{}", self.suffix())
    }

    /// The asset an id is of, and which form of it, if it is of one.
    pub fn split(id: &str) -> (&str, Option<Form>) {
        [Form::Drawn, Form::Hulls]
            .into_iter()
            .find_map(|form| Some((id.strip_suffix(form.suffix())?, Some(form))))
            .unwrap_or((id, None))
    }
}

/// Our own figure, which stands for the picture of any person: no player's own avatar is
/// fetched.
pub const PERSON: &str = "placewright://thumbnails/person";

/// A thumbnail as `rbxthumb://type=Asset&id=123&w=150&h=150` names one, without its size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thumbnail {
    /// What it is a picture of, as [`TYPES`](Self::TYPES) writes it.
    pub of: &'static str,
    pub id: u64,
}

impl Thumbnail {
    /// Every type of thumbnail the public documentation of content addresses lists.
    pub const TYPES: [&'static str; 13] = [
        "Asset",
        "Avatar",
        "AvatarBust",
        "AvatarHeadShot",
        "BadgeIcon",
        "BundleThumbnail",
        "FontFamily",
        "GameIcon",
        "GamePass",
        "GameThumbnail",
        "GroupIcon",
        "Look",
        "Outfit",
    ];

    /// Reads a reference to a thumbnail, its parts in any order and any case.
    pub fn read(reference: &str) -> Option<Thumbnail> {
        const START: &str = "rbxthumb://";
        let reference = reference.trim();
        let start = reference.get(..START.len())?;
        if !start.eq_ignore_ascii_case(START) {
            return None;
        }
        let part = |name: &str| {
            reference[START.len()..].split('&').find_map(|part| {
                let (key, value) = part.split_once('=')?;
                key.eq_ignore_ascii_case(name).then_some(value)
            })
        };
        let of = part("type")?;
        Some(Thumbnail {
            of: Self::TYPES
                .into_iter()
                .find(|known| known.eq_ignore_ascii_case(of))?,
            id: part("id")?.parse().ok()?,
        })
    }

    /// The reference it is kept under, its size left out.
    pub fn reference(&self) -> String {
        format!("rbxthumb://type={}&id={}", self.of, self.id)
    }

    /// What stands for one the game has no picture of: the image it is of, the game's
    /// icon, or our own figure for a person.
    pub fn stands_for(&self) -> Option<String> {
        Some(match self.of {
            "Asset" => asset(self.id),
            "GameIcon" => GAME_ICON.to_owned(),
            "Avatar" | "AvatarBust" | "AvatarHeadShot" | "Outfit" | "Look" => PERSON.to_owned(),
            _ => return None,
        })
    }
}

/// The content id of the mesh a union was made into, by the hash of the mesh.
pub fn union(hash: &crate::Hash) -> String {
    format!("{SCHEME}unions/{hash}")
}

/// Whether a content id is that of a mesh a union was made into.
pub fn is_union(id: &str) -> bool {
    let name = id.strip_prefix(SCHEME);
    name.is_some_and(|name| name.starts_with("unions/"))
}

/// The folders in an assets folder whose files stand for references that name no asset
/// id: each is the scheme of such a reference.
pub const NAMED_FOLDERS: [&str; 3] = ["rbxasset", "rbxgameasset", "rbxthumb"];

/// A file's name less its extension: up to five letters and digits, not digits alone.
fn less_extension(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, end))
            if !stem.is_empty()
                && !stem.ends_with('/')
                && (1..=5).contains(&end.len())
                && end.bytes().all(|b| b.is_ascii_alphanumeric())
                && !end.bytes().all(|b| b.is_ascii_digit()) =>
        {
            stem
        }
        _ => name,
    }
}

/// The file in an assets folder that stands for a reference that names no asset id, by its
/// path there less its extension: `rbxasset/textures/Star` for
/// `rbxasset://textures/Star.png`, `rbxgameasset/Images/My Potion` and
/// `rbxthumb/GamePass-12`. Two references with one file differ by case alone, or by what
/// no file's name can hold.
pub fn file_of(reference: &str) -> Option<String> {
    if let Some(thumbnail) = Thumbnail::read(reference) {
        return Some(format!("rbxthumb/{}-{}", thumbnail.of, thumbnail.id));
    }
    let (scheme, path) = reference.trim().split_once("://")?;
    let folder = NAMED_FOLDERS[..2]
        .iter()
        .find(|known| known.eq_ignore_ascii_case(scheme))?;
    let path = path.replace("%20", " ").replace('\\', "/");
    let fit = |c: char| match c {
        '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
        c if c.is_control() => '_',
        c => c,
    };
    let path: String = path.chars().map(fit).collect();
    let mut parts = path.split('/');
    // No part may leave the folder, or be one that a system drops the end of.
    let whole = parts.all(|part| !part.is_empty() && !part.ends_with(['.', ' ']));
    whole.then(|| format!("{folder}/{}", less_extension(&path)))
}

/// The reference that a file of an assets folder stands for, by its path there with `/`
/// between its parts, as `rbxthumb/GamePass-12.png`. `None` for one in no folder of
/// [`NAMED_FOLDERS`].
pub fn reference_of(path: &str) -> Option<String> {
    let (folder, rest) = path.split_once('/')?;
    let folder = NAMED_FOLDERS
        .iter()
        .find(|known| known.eq_ignore_ascii_case(folder))?;
    match *folder {
        "rbxthumb" => {
            let (of, id) = less_extension(rest).rsplit_once('-')?;
            let written = format!("rbxthumb://type={of}&id={id}");
            Thumbnail::read(&written).map(|thumbnail| thumbnail.reference())
        }
        "rbxgameasset" => Some(format!("{folder}://{}", less_extension(rest))),
        _ => Some(format!("{folder}://{rest}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reference_that_names_no_id_has_a_file_of_its_own() {
        for (reference, file) in [
            ("rbxasset://textures/Star.png", "rbxasset/textures/Star"),
            ("RBXASSET://sounds\\v1.5", "rbxasset/sounds/v1.5"),
            (
                "rbxgameasset://Images/My%20Potion",
                "rbxgameasset/Images/My Potion",
            ),
            (
                "rbxthumb://type=gamepass&w=150&h=150&id=12",
                "rbxthumb/GamePass-12",
            ),
        ] {
            assert_eq!(file_of(reference).as_deref(), Some(file), "{reference}");
        }
        for reference in [
            "rbxasset://../secret",
            "rbxasset:///a",
            "rbxasset://a/. /b",
            "rbxassetid://5",
            "rbxhttp://a",
            "rbxthumb://type=Nothing&id=5",
        ] {
            assert_eq!(file_of(reference), None, "{reference}");
        }
        for (file, reference) in [
            (
                "rbxasset/textures/Star.png",
                Some("rbxasset://textures/Star.png"),
            ),
            (
                "rbxgameasset/Images/My Potion.tga",
                Some("rbxgameasset://Images/My Potion"),
            ),
            (
                "rbxthumb/GamePass-12.png",
                Some("rbxthumb://type=GamePass&id=12"),
            ),
            ("rbxthumb/notes.txt", None),
            ("other/a.png", None),
            ("a.png", None),
        ] {
            assert_eq!(reference_of(file).as_deref(), reference, "{file}");
            if let Some(reference) = reference {
                let again = file_of(reference).unwrap();
                assert_eq!(again, less_extension(file), "{file}");
            }
        }
    }
}
