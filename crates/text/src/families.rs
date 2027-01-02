//! The font files, and which of them each family a place may name is drawn with.

/// One font file: its content id in a pack, and its name in `assets/fonts`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FontFile {
    pub id: &'static str,
    pub name: &'static str,
}

macro_rules! files {
    ($($item:ident = $name:literal,)*) => {
        /// A font file, by its place in [`FONT_FILES`].
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub(crate) enum File { $($item,)* }

        impl File {
            pub(crate) const ALL: &'static [File] = &[$(File::$item,)*];
        }

        /// Every font file the engine ships.
        pub const FONT_FILES: &[FontFile] = &[$(FontFile {
            id: concat!("placewright://fonts/", $name),
            name: $name,
        },)*];
    };
}

files! {
    AmaticBold = "AmaticSC-Bold.ttf",
    Amatic = "AmaticSC-Regular.ttf",
    Arimo = "Arimo.ttf",
    Balthazar = "Balthazar.ttf",
    Bangers = "Bangers.ttf",
    ComicAngular = "ComicNeueAngular-Bold.ttf",
    Creepster = "Creepster.ttf",
    DenkOne = "DenkOne.ttf",
    Electrolize = "Electrolize.ttf",
    Fanwood = "FanwoodText.ttf",
    Fondamento = "Fondamento.ttf",
    FredokaOne = "FredokaOne.ttf",
    Gilda = "GildaDisplay.ttf",
    Grenze = "GrenzeGotisch.ttf",
    FellDoublePica = "IMFellDoublePica.ttf",
    Inconsolata = "Inconsolata.ttf",
    IndieFlower = "IndieFlower.ttf",
    Josefin = "JosefinSans.ttf",
    Jura = "Jura.ttf",
    KalamBold = "Kalam-Bold.ttf",
    KalamLight = "Kalam-Light.ttf",
    Kalam = "Kalam.ttf",
    LuckiestGuy = "LuckiestGuy.ttf",
    MerriweatherBlack = "Merriweather-Black.ttf",
    MerriweatherBold = "Merriweather-Bold.ttf",
    MerriweatherLight = "Merriweather-Light.ttf",
    Merriweather = "Merriweather-Regular.ttf",
    Michroma = "Michroma.ttf",
    Montserrat = "Montserrat.ttf",
    NobileBold = "Nobile-Bold.ttf",
    NobileMedium = "Nobile-Medium.ttf",
    Nobile = "Nobile-Regular.ttf",
    Nunito = "Nunito.ttf",
    Oswald = "Oswald.ttf",
    Overpass = "Overpass.ttf",
    PatrickHand = "PatrickHand.ttf",
    PermanentMarker = "PermanentMarker.ttf",
    PressStart = "PressStart2P.ttf",
    Roboto = "Roboto.ttf",
    RobotoMono = "RobotoMono.ttf",
    SarpanchBlack = "Sarpanch-Black.ttf",
    SarpanchBold = "Sarpanch-Bold.ttf",
    SarpanchExtraBold = "Sarpanch-ExtraBold.ttf",
    SarpanchMedium = "Sarpanch-Medium.ttf",
    SarpanchSemibold = "Sarpanch-SemiBold.ttf",
    Sarpanch = "Sarpanch.ttf",
    SourceSansItalic = "SourceSans3-Italic.ttf",
    SourceSans = "SourceSans3.ttf",
    SpecialElite = "SpecialElite.ttf",
    TitilliumBlack = "TitilliumWeb-Black.ttf",
    TitilliumBold = "TitilliumWeb-Bold.ttf",
    TitilliumExtraLight = "TitilliumWeb-ExtraLight.ttf",
    TitilliumLight = "TitilliumWeb-Light.ttf",
    Titillium = "TitilliumWeb-Regular.ttf",
    TitilliumSemibold = "TitilliumWeb-SemiBold.ttf",
    WixMadefor = "WixMadeforText.ttf",
}

/// A font file: one of the engine's, or one of the game's own by its place among those
/// its [families](GameFamily) name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum FontRef {
    Ours(File),
    Game(u32),
    /// One of the system's own, by its place among those found.
    System(u16),
    /// None: text that the system draws itself.
    Drawn,
    /// None: an emoji, which the system draws.
    Emoji,
}

/// The first line of a game's own font family, as `placewright_place::supply` writes one.
const GAME_FAMILY: &str = "placewright-font-family 1";

/// Whether a family's address is that of an asset, and not of a font Studio ships.
pub(crate) fn is_asset(address: &str) -> bool {
    let start = |word: &str| {
        address
            .get(..word.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(word))
    };
    start("rbxassetid://") || start("asset://") || start("http://") || start("https://")
}

/// One face of a game's own font family.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GameFace {
    pub weight: u16,
    pub italic: bool,
    pub file: String,
}

/// Reads a game's own font family: a line for each face, `face <weight> <normal|italic>
/// <reference>`. `None` for a file that is none.
pub(crate) fn game_family(bytes: &[u8]) -> Option<Vec<GameFace>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let lines = text.strip_prefix(GAME_FAMILY)?.lines();
    let faces: Vec<_> = lines
        .filter_map(|line| {
            let mut words = line.strip_prefix("face ")?.splitn(3, ' ');
            Some(GameFace {
                weight: words.next()?.parse().ok()?,
                italic: words.next()? == "italic",
                file: words.next()?.to_owned(),
            })
        })
        .collect();
    (!faces.is_empty()).then_some(faces)
}

impl File {
    pub(crate) fn info(self) -> &'static FontFile {
        &FONT_FILES[self as usize]
    }

    pub(crate) fn of_id(id: &str) -> Option<File> {
        File::ALL.iter().copied().find(|file| file.info().id == id)
    }
}

/// One file of a family and the weights it has, the lightest and the heaviest.
struct Cut {
    file: File,
    weights: (u16, u16),
    italic: bool,
}

struct Family {
    names: &'static [&'static str],
    cuts: &'static [Cut],
    /// The width asked of a file with a width axis, in percent.
    width: u16,
    /// The ascent and descent to take, in ems, where the file's own would make text of
    /// one size larger or smaller than in the font the family is on Roblox, by that
    /// font's own public file.
    line: Option<(f32, f32)>,
}

const fn upright(file: File, lightest: u16, heaviest: u16) -> Cut {
    Cut {
        file,
        weights: (lightest, heaviest),
        italic: false,
    }
}

const fn italic(file: File, lightest: u16, heaviest: u16) -> Cut {
    Cut {
        file,
        weights: (lightest, heaviest),
        italic: true,
    }
}

const fn family(names: &'static [&'static str], cuts: &'static [Cut]) -> Family {
    Family {
        names,
        cuts,
        width: 100,
        line: None,
    }
}

/// Every family Roblox's public reference for `Font` lists, and Gotham under its old
/// names. The first is the one an unknown family is drawn with.
static FAMILIES: &[Family] = &[
    Family {
        names: &["SourceSansPro"],
        cuts: &[
            upright(File::SourceSans, 200, 900),
            italic(File::SourceSansItalic, 200, 900),
        ],
        width: 100,
        line: Some((0.984, 0.273)),
    },
    family(
        &["Montserrat", "GothamSSm", "Gotham", "BuilderExtended"],
        &[upright(File::Montserrat, 100, 900)],
    ),
    family(&["BuilderSans"], &[upright(File::WixMadefor, 400, 800)]),
    family(
        &["Arimo", "LegacyArial", "Arial"],
        &[upright(File::Arimo, 400, 700)],
    ),
    family(&["Roboto"], &[upright(File::Roboto, 100, 900)]),
    Family {
        names: &["RobotoCondensed"],
        cuts: &[upright(File::Roboto, 100, 900)],
        width: 75,
        line: None,
    },
    family(
        &["RobotoMono", "BuilderMono"],
        &[upright(File::RobotoMono, 100, 700)],
    ),
    family(&["Inconsolata"], &[upright(File::Inconsolata, 200, 900)]),
    Family {
        names: &["Ubuntu"],
        cuts: &[
            upright(File::Nobile, 400, 400),
            upright(File::NobileMedium, 500, 500),
            upright(File::NobileBold, 700, 700),
        ],
        width: 100,
        line: Some((0.983, 0.199)),
    },
    family(&["HighwayGothic"], &[upright(File::Overpass, 100, 900)]),
    family(&["Zekton"], &[upright(File::Electrolize, 400, 400)]),
    family(&["Jura"], &[upright(File::Jura, 300, 700)]),
    family(
        &["ComicNeueAngular"],
        &[upright(File::ComicAngular, 700, 700)],
    ),
    family(&["Nunito"], &[upright(File::Nunito, 200, 1000)]),
    family(&["Oswald"], &[upright(File::Oswald, 200, 700)]),
    family(&["JosefinSans"], &[upright(File::Josefin, 100, 700)]),
    family(&["GrenzeGotisch"], &[upright(File::Grenze, 100, 900)]),
    family(
        &["Merriweather"],
        &[
            upright(File::Merriweather, 400, 400),
            upright(File::MerriweatherLight, 300, 300),
            upright(File::MerriweatherBold, 700, 700),
            upright(File::MerriweatherBlack, 900, 900),
        ],
    ),
    family(
        &["TitilliumWeb"],
        &[
            upright(File::Titillium, 400, 400),
            upright(File::TitilliumExtraLight, 200, 200),
            upright(File::TitilliumLight, 300, 300),
            upright(File::TitilliumSemibold, 600, 600),
            upright(File::TitilliumBold, 700, 700),
            upright(File::TitilliumBlack, 900, 900),
        ],
    ),
    family(
        &["AmaticSC"],
        &[
            upright(File::Amatic, 400, 400),
            upright(File::AmaticBold, 700, 700),
        ],
    ),
    family(
        &["RomanAntique"],
        &[upright(File::FellDoublePica, 400, 400)],
    ),
    family(&["AccanthisADFStd"], &[upright(File::Gilda, 400, 400)]),
    family(&["Guru"], &[upright(File::Fanwood, 400, 400)]),
    family(&["Balthazar"], &[upright(File::Balthazar, 400, 400)]),
    family(&["Bangers"], &[upright(File::Bangers, 400, 400)]),
    family(&["Creepster"], &[upright(File::Creepster, 400, 400)]),
    family(&["DenkOne"], &[upright(File::DenkOne, 400, 400)]),
    family(&["Fondamento"], &[upright(File::Fondamento, 400, 400)]),
    family(&["FredokaOne"], &[upright(File::FredokaOne, 400, 400)]),
    family(&["IndieFlower"], &[upright(File::IndieFlower, 400, 400)]),
    family(
        &["Kalam"],
        &[
            upright(File::Kalam, 400, 400),
            upright(File::KalamLight, 300, 300),
            upright(File::KalamBold, 700, 700),
        ],
    ),
    family(&["LuckiestGuy"], &[upright(File::LuckiestGuy, 400, 400)]),
    family(&["Michroma"], &[upright(File::Michroma, 400, 400)]),
    family(&["PatrickHand"], &[upright(File::PatrickHand, 400, 400)]),
    family(
        &["PermanentMarker"],
        &[upright(File::PermanentMarker, 400, 400)],
    ),
    family(&["PressStart2P"], &[upright(File::PressStart, 400, 400)]),
    family(
        &["Sarpanch"],
        &[
            upright(File::Sarpanch, 400, 400),
            upright(File::SarpanchMedium, 500, 500),
            upright(File::SarpanchSemibold, 600, 600),
            upright(File::SarpanchBold, 700, 700),
            upright(File::SarpanchExtraBold, 800, 800),
            upright(File::SarpanchBlack, 900, 900),
        ],
    ),
    family(&["SpecialElite"], &[upright(File::SpecialElite, 400, 400)]),
];

/// Every family name the engine has a font for.
pub fn family_names() -> impl Iterator<Item = &'static str> {
    FAMILIES
        .iter()
        .flat_map(|family| family.names.iter().copied())
}

fn find(name: &str) -> Option<&'static Family> {
    FAMILIES.iter().find(|family| {
        family
            .names
            .iter()
            .any(|known| known.eq_ignore_ascii_case(name))
    })
}

pub(crate) fn is_known(name: &str) -> bool {
    find(name).is_some()
}

/// The name of a family Studio ships, as its own file spells it, and the weight of each
/// face the engine has for it with whether it is italic.
pub(crate) fn describe(address: &str) -> Option<(String, Vec<(u16, bool)>)> {
    let file = address.strip_prefix("rbxasset://fonts/families/")?;
    let family = file.strip_suffix(".json")?;
    let known = find(family)?;
    let mut name = String::new();
    let mut before = ' ';
    for letter in family.chars() {
        if letter.is_uppercase() && before.is_lowercase() {
            name.push(' ');
        }
        name.push(letter);
        before = letter;
    }
    let mut faces = Vec::new();
    for cut in known.cuts {
        let (least, most) = cut.weights;
        let weights = (least..=most.min(900)).step_by(100);
        faces.extend(weights.map(|weight| (weight, cut.italic)));
    }
    faces.sort_unstable();
    Some((name, faces))
}

/// What draws a face: a file, where on its axes, and what is made up for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Choice {
    pub file: FontRef,
    pub weight: u16,
    pub width: u16,
    /// Whether an upright file is slanted to stand for an italic.
    pub slant: bool,
    /// Whether a lighter file is thickened to stand for a bold.
    pub bold: bool,
    pub line: Option<(f32, f32)>,
}

/// The least weight that is a bold, for which a file lighter than it is thickened.
pub(crate) const BOLD: u16 = 600;

/// Whether a family is the one of `Enum.Font.Legacy`.
pub(crate) fn is_legacy(address: &str) -> bool {
    address.ends_with("/LegacyArial.json")
}

/// What draws a face: the family's nearest weight, in the style asked for if it has a
/// file of it.
pub(crate) fn choose(address: &str, weight: u16, italic: bool) -> Choice {
    let name = address.rsplit('/').next().unwrap_or(address);
    let name = name.strip_suffix(".json").unwrap_or(name);
    let family = find(name).unwrap_or(&FAMILIES[0]);
    let has_italic = italic && family.cuts.iter().any(|cut| cut.italic);
    let clamp = |cut: &Cut| weight.clamp(cut.weights.0, cut.weights.1);
    let cut = family
        .cuts
        .iter()
        .filter(|cut| cut.italic == has_italic)
        .min_by_key(|cut| clamp(cut).abs_diff(weight))
        .unwrap_or(&family.cuts[0]);
    Choice {
        file: FontRef::Ours(cut.file),
        weight: clamp(cut),
        width: family.width,
        slant: italic && !has_italic,
        bold: weight >= BOLD && clamp(cut) < BOLD,
        line: family.line,
    }
}

/// What draws a character another font lacks, with one of the engine's files: its nearest
/// weight.
pub(crate) fn stand_in(file: File, weight: u16, italic: bool) -> Choice {
    let mut cuts = FAMILIES.iter().flat_map(|family| family.cuts);
    let (lightest, heaviest, is_italic) = cuts
        .find(|cut| cut.file == file)
        .map_or((400, 400, false), |cut| {
            (cut.weights.0, cut.weights.1, cut.italic)
        });
    Choice {
        file: FontRef::Ours(file),
        weight: weight.clamp(lightest, heaviest),
        width: 100,
        slant: italic && !is_italic,
        bold: weight >= BOLD && heaviest < BOLD,
        line: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_face_is_drawn_with_its_familys_nearest_file() {
        let address = |name: &str| format!("rbxasset://fonts/families/{name}.json");
        let gotham = choose(&address("GothamSSm"), 900, true);
        let ours = FontRef::Ours;
        assert_eq!((gotham.file, gotham.weight), (ours(File::Montserrat), 900));
        assert!(gotham.slant);
        let source = choose(&address("SourceSansPro"), 700, true);
        assert_eq!(source.file, ours(File::SourceSansItalic));
        assert!(!source.slant);
        assert_eq!(
            choose(&address("Merriweather"), 600, false).file,
            ours(File::MerriweatherBold)
        );
        let bangers = choose(&address("Bangers"), 900, false);
        assert_eq!((bangers.weight, bangers.bold), (400, true));
        assert!(!choose(&address("Bangers"), 500, false).bold);
        assert!(!source.bold);
        assert_eq!(choose(&address("RobotoCondensed"), 400, false).width, 75);
        assert_eq!(
            choose("rbxassetid://1", 400, false).file,
            ours(File::SourceSans)
        );
        let (name, faces) = describe(&address("SourceSansPro")).unwrap();
        assert_eq!((&*name, faces.len()), ("Source Sans Pro", 16));
        assert_eq!(&faces[..2], &[(200, false), (200, true)]);
        assert_eq!(describe(&address("Nope")), None);
        assert!(is_asset("rbxassetid://1") && !is_asset(&address("Jura")));
    }

    #[test]
    fn every_file_is_used_and_no_family_is_named_twice() {
        for file in File::ALL {
            assert!(FAMILIES
                .iter()
                .any(|family| family.cuts.iter().any(|cut| cut.file == *file)));
        }
        let mut names: Vec<_> = family_names().collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count);
    }
}
