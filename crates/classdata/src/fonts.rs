//! The older `Font` enum and the font face each of its items stands for, as the public
//! documentation of `Font.fromEnum` lists them.

use placewright_core::value::{Font, FontStyle};

/// The number of `Enum.Font.Unknown`, which a face that no item stands for reads as.
pub const UNKNOWN_FONT: u32 = 100;

const REGULAR: u16 = 400;
const UPRIGHT: FontStyle = FontStyle::Normal;

/// Each item's number, with its family's name, its weight and its style. An item that
/// shares a face with an earlier one is never read back; none does.
const FONTS: [(u32, &str, u16, FontStyle); 52] = [
    (0, "LegacyArial", REGULAR, UPRIGHT),
    (1, "Arial", REGULAR, UPRIGHT),
    (2, "Arial", 700, UPRIGHT),
    (3, "SourceSansPro", REGULAR, UPRIGHT),
    (4, "SourceSansPro", 700, UPRIGHT),
    (5, "SourceSansPro", 300, UPRIGHT),
    (6, "SourceSansPro", REGULAR, FontStyle::Italic),
    (7, "AccanthisADFStd", REGULAR, UPRIGHT),
    (8, "Guru", REGULAR, UPRIGHT),
    (9, "ComicNeueAngular", REGULAR, UPRIGHT),
    (10, "Inconsolata", REGULAR, UPRIGHT),
    (11, "HighwayGothic", REGULAR, UPRIGHT),
    (12, "Zekton", REGULAR, UPRIGHT),
    (13, "PressStart2P", REGULAR, UPRIGHT),
    (14, "Balthazar", REGULAR, UPRIGHT),
    (15, "RomanAntique", REGULAR, UPRIGHT),
    (16, "SourceSansPro", 600, UPRIGHT),
    (17, "GothamSSm", REGULAR, UPRIGHT),
    (18, "GothamSSm", 500, UPRIGHT),
    (19, "GothamSSm", 700, UPRIGHT),
    (20, "GothamSSm", 900, UPRIGHT),
    (21, "AmaticSC", REGULAR, UPRIGHT),
    (22, "Bangers", REGULAR, UPRIGHT),
    (23, "Creepster", REGULAR, UPRIGHT),
    (24, "DenkOne", REGULAR, UPRIGHT),
    (25, "Fondamento", REGULAR, UPRIGHT),
    (26, "FredokaOne", REGULAR, UPRIGHT),
    (27, "GrenzeGotisch", REGULAR, UPRIGHT),
    (28, "IndieFlower", REGULAR, UPRIGHT),
    (29, "JosefinSans", REGULAR, UPRIGHT),
    (30, "Jura", REGULAR, UPRIGHT),
    (31, "Kalam", REGULAR, UPRIGHT),
    (32, "LuckiestGuy", REGULAR, UPRIGHT),
    (33, "Merriweather", REGULAR, UPRIGHT),
    (34, "Michroma", REGULAR, UPRIGHT),
    (35, "Nunito", REGULAR, UPRIGHT),
    (36, "Oswald", REGULAR, UPRIGHT),
    (37, "PatrickHand", REGULAR, UPRIGHT),
    (38, "PermanentMarker", REGULAR, UPRIGHT),
    (39, "Roboto", REGULAR, UPRIGHT),
    (40, "RobotoCondensed", REGULAR, UPRIGHT),
    (41, "RobotoMono", REGULAR, UPRIGHT),
    (42, "Sarpanch", REGULAR, UPRIGHT),
    (43, "SpecialElite", REGULAR, UPRIGHT),
    (44, "TitilliumWeb", REGULAR, UPRIGHT),
    (45, "Ubuntu", REGULAR, UPRIGHT),
    (46, "BuilderSans", REGULAR, UPRIGHT),
    (47, "BuilderSans", 500, UPRIGHT),
    (48, "BuilderSans", 700, UPRIGHT),
    (49, "BuilderSans", 800, UPRIGHT),
    (50, "Arimo", REGULAR, UPRIGHT),
    (51, "Arimo", 700, UPRIGHT),
];

/// The content name of a bundled font family.
pub fn font_family(name: &str) -> String {
    format!("rbxasset://fonts/families/{name}.json")
}

/// The face a `Font` item stands for; `None` for `Unknown`.
pub fn font_of_item(item: u32) -> Option<Font> {
    let (_, family, weight, style) = FONTS.iter().find(|(number, ..)| *number == item)?;
    Some(Font {
        family: font_family(family).into(),
        weight: *weight,
        style: *style,
    })
}

/// The number of the `Font` item that stands for exactly this face, or
/// [`UNKNOWN_FONT`].
pub fn item_of_font(font: &Font) -> u32 {
    let name = font.family.strip_prefix("rbxasset://fonts/families/");
    let Some(name) = name.and_then(|name| name.strip_suffix(".json")) else {
        return UNKNOWN_FONT;
    };
    let found = FONTS.iter().find(|(_, family, weight, style)| {
        *family == name && *weight == font.weight && *style == font.style
    });
    found.map_or(UNKNOWN_FONT, |(number, ..)| *number)
}
