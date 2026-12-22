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
    ComicBold = "ComicNeue-Bold.ttf",
    ComicLight = "ComicNeue-Light.ttf",
    Comic = "ComicNeue-Regular.ttf",
    Creepster = "Creepster.ttf",
    DenkOne = "DenkOne.ttf",
    FigtreeItalic = "Figtree-Italic.ttf",
    Figtree = "Figtree.ttf",
    Fondamento = "Fondamento.ttf",
    FredokaOne = "FredokaOne.ttf",
    Gilda = "GildaDisplay.ttf",
    Grenze = "GrenzeGotisch.ttf",
    Inconsolata = "Inconsolata.ttf",
    IndieFlower = "IndieFlower.ttf",
    Josefin = "JosefinSans.ttf",
    Jura = "Jura.ttf",
    Kalam = "Kalam.ttf",
    LuckiestGuy = "LuckiestGuy.ttf",
    MerriweatherBold = "Merriweather-Bold.ttf",
    Merriweather = "Merriweather-Regular.ttf",
    Michroma = "Michroma.ttf",
    Montserrat = "Montserrat.ttf",
    Nunito = "Nunito.ttf",
    Oswald = "Oswald.ttf",
    Overpass = "Overpass.ttf",
    PatrickHand = "PatrickHand.ttf",
    PermanentMarker = "PermanentMarker.ttf",
    PressStart = "PressStart2P.ttf",
    Roboto = "Roboto.ttf",
    RobotoMono = "RobotoMono.ttf",
    Rosarivo = "Rosarivo.ttf",
    Sarpanch = "Sarpanch.ttf",
    SourceSansItalic = "SourceSans3-Italic.ttf",
    SourceSans = "SourceSans3.ttf",
    SpecialElite = "SpecialElite.ttf",
    TitilliumBold = "TitilliumWeb-Bold.ttf",
    TitilliumLight = "TitilliumWeb-Light.ttf",
    Titillium = "TitilliumWeb-Regular.ttf",
    TitilliumSemibold = "TitilliumWeb-SemiBold.ttf",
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
    /// The ascent and descent, in ems, of the font Roblox shows for the family, from that
    /// font's own public file, where ours has others: it makes the letters as large at
    /// one text size.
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
    family(
        &["BuilderSans"],
        &[
            upright(File::Figtree, 300, 900),
            italic(File::FigtreeItalic, 300, 900),
        ],
    ),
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
            upright(File::Figtree, 300, 900),
            italic(File::FigtreeItalic, 300, 900),
        ],
        width: 100,
        line: Some((0.932, 0.189)),
    },
    family(&["HighwayGothic"], &[upright(File::Overpass, 100, 900)]),
    family(&["Zekton", "Jura"], &[upright(File::Jura, 300, 700)]),
    family(
        &["ComicNeueAngular"],
        &[
            upright(File::Comic, 400, 400),
            upright(File::ComicLight, 300, 300),
            upright(File::ComicBold, 700, 700),
        ],
    ),
    family(&["Nunito"], &[upright(File::Nunito, 200, 1000)]),
    family(&["Oswald"], &[upright(File::Oswald, 200, 700)]),
    family(&["JosefinSans"], &[upright(File::Josefin, 100, 700)]),
    family(&["GrenzeGotisch"], &[upright(File::Grenze, 100, 900)]),
    family(
        &["Merriweather"],
        &[
            upright(File::Merriweather, 400, 400),
            upright(File::MerriweatherBold, 700, 700),
        ],
    ),
    family(
        &["TitilliumWeb"],
        &[
            upright(File::Titillium, 400, 400),
            upright(File::TitilliumLight, 300, 300),
            upright(File::TitilliumSemibold, 600, 600),
            upright(File::TitilliumBold, 700, 700),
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
        &["AccanthisADFStd", "RomanAntique"],
        &[upright(File::Rosarivo, 400, 400)],
    ),
    family(&["Guru"], &[upright(File::Gilda, 400, 400)]),
    family(&["Balthazar"], &[upright(File::Balthazar, 400, 400)]),
    family(&["Bangers"], &[upright(File::Bangers, 400, 400)]),
    family(&["Creepster"], &[upright(File::Creepster, 400, 400)]),
    family(&["DenkOne"], &[upright(File::DenkOne, 400, 400)]),
    family(&["Fondamento"], &[upright(File::Fondamento, 400, 400)]),
    family(&["FredokaOne"], &[upright(File::FredokaOne, 400, 400)]),
    family(&["IndieFlower"], &[upright(File::IndieFlower, 400, 400)]),
    family(&["Kalam"], &[upright(File::Kalam, 400, 400)]),
    family(&["LuckiestGuy"], &[upright(File::LuckiestGuy, 400, 400)]),
    family(&["Michroma"], &[upright(File::Michroma, 400, 400)]),
    family(&["PatrickHand"], &[upright(File::PatrickHand, 400, 400)]),
    family(
        &["PermanentMarker"],
        &[upright(File::PermanentMarker, 400, 400)],
    ),
    family(&["PressStart2P"], &[upright(File::PressStart, 400, 400)]),
    family(&["Sarpanch"], &[upright(File::Sarpanch, 400, 400)]),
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

/// What draws a face: a file, where on its axes, and what is made up for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Choice {
    pub file: File,
    pub weight: u16,
    pub width: u16,
    /// Whether an upright file is slanted to stand for an italic.
    pub slant: bool,
    pub line: Option<(f32, f32)>,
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
        file: cut.file,
        weight: clamp(cut),
        width: family.width,
        slant: italic && !has_italic,
        line: family.line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_face_is_drawn_with_its_familys_nearest_file() {
        let address = |name: &str| format!("rbxasset://fonts/families/{name}.json");
        let gotham = choose(&address("GothamSSm"), 900, true);
        assert_eq!((gotham.file, gotham.weight), (File::Montserrat, 900));
        assert!(gotham.slant);
        let source = choose(&address("SourceSansPro"), 700, true);
        assert_eq!(source.file, File::SourceSansItalic);
        assert!(!source.slant);
        assert_eq!(
            choose(&address("Merriweather"), 600, false).file,
            File::MerriweatherBold
        );
        assert_eq!(choose(&address("Bangers"), 900, false).weight, 400);
        assert_eq!(choose(&address("RobotoCondensed"), 400, false).width, 75);
        assert_eq!(choose("rbxassetid://1", 400, false).file, File::SourceSans);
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
