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

/// The game's icon, a PNG, where its project gives one. A client's pack carries it,
/// as every image; a server's does not.
pub const GAME_ICON: &str = "placewright://game/icon";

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
