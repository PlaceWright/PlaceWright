//! A face as a place names it, and the faces the items of `Enum.Font` stand for.

use std::rc::Rc;

/// A face as a place names it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Face {
    /// The family's address, such as `rbxasset://fonts/families/GothamSSm.json`.
    pub family: Rc<str>,
    /// From 100, thin, to 900, heavy; 400 is regular.
    pub weight: u16,
    pub italic: bool,
}

impl Face {
    pub fn new(family: &str, weight: u16, italic: bool) -> Face {
        Face {
            family: Rc::from(family),
            weight,
            italic,
        }
    }

    /// The regular face of a family given by its name alone, such as `FredokaOne`.
    pub fn from_name(name: &str) -> Face {
        Face::new(
            &format!("rbxasset://fonts/families/{name}.json"),
            400,
            false,
        )
    }

    /// The face an item of `Enum.Font` stands for, by the item's name. None for a name
    /// that is no item, and for `Unknown`.
    pub fn from_legacy(name: &str) -> Option<Face> {
        let (_, family, weight) = LEGACY.iter().find(|(item, ..)| *item == name)?;
        let mut face = Face::from_name(family);
        face.weight = *weight;
        face.italic = name == "SourceSansItalic";
        Some(face)
    }
}

/// Each item of `Enum.Font` with its family and weight, as Roblox's public reference
/// for `Font.fromEnum` lists them.
const LEGACY: [(&str, &str, u16); 52] = [
    ("Legacy", "LegacyArial", 400),
    ("Arial", "Arimo", 400),
    ("ArialBold", "Arimo", 700),
    ("SourceSans", "SourceSansPro", 400),
    ("SourceSansBold", "SourceSansPro", 700),
    ("SourceSansLight", "SourceSansPro", 300),
    ("SourceSansItalic", "SourceSansPro", 400),
    ("SourceSansSemibold", "SourceSansPro", 600),
    ("Bodoni", "AccanthisADFStd", 400),
    ("Garamond", "Guru", 400),
    ("Cartoon", "ComicNeueAngular", 400),
    ("Code", "Inconsolata", 400),
    ("Highway", "HighwayGothic", 400),
    ("SciFi", "Zekton", 400),
    ("Arcade", "PressStart2P", 400),
    ("Fantasy", "Balthazar", 400),
    ("Antique", "RomanAntique", 400),
    ("Gotham", "Montserrat", 400),
    ("GothamMedium", "Montserrat", 500),
    ("GothamBold", "Montserrat", 700),
    ("GothamBlack", "Montserrat", 900),
    ("AmaticSC", "AmaticSC", 400),
    ("Bangers", "Bangers", 400),
    ("Creepster", "Creepster", 400),
    ("DenkOne", "DenkOne", 400),
    ("Fondamento", "Fondamento", 400),
    ("FredokaOne", "FredokaOne", 400),
    ("GrenzeGotisch", "GrenzeGotisch", 400),
    ("IndieFlower", "IndieFlower", 400),
    ("JosefinSans", "JosefinSans", 400),
    ("Jura", "Jura", 400),
    ("Kalam", "Kalam", 400),
    ("LuckiestGuy", "LuckiestGuy", 400),
    ("Merriweather", "Merriweather", 400),
    ("Michroma", "Michroma", 400),
    ("Nunito", "Nunito", 400),
    ("Oswald", "Oswald", 400),
    ("PatrickHand", "PatrickHand", 400),
    ("PermanentMarker", "PermanentMarker", 400),
    ("Roboto", "Roboto", 400),
    ("RobotoCondensed", "RobotoCondensed", 400),
    ("RobotoMono", "RobotoMono", 400),
    ("Sarpanch", "Sarpanch", 400),
    ("SpecialElite", "SpecialElite", 400),
    ("TitilliumWeb", "TitilliumWeb", 400),
    ("Ubuntu", "Ubuntu", 400),
    ("BuilderSans", "BuilderSans", 400),
    ("BuilderSansMedium", "BuilderSans", 500),
    ("BuilderSansBold", "BuilderSans", 700),
    ("BuilderSansExtraBold", "BuilderSans", 800),
    ("Arimo", "Arimo", 400),
    ("ArimoBold", "Arimo", 700),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_of_the_old_enum_have_their_faces() {
        let bold = Face::from_legacy("GothamBold").unwrap();
        assert_eq!(&*bold.family, "rbxasset://fonts/families/Montserrat.json");
        assert_eq!((bold.weight, bold.italic), (700, false));
        assert!(Face::from_legacy("SourceSansItalic").unwrap().italic);
        assert_eq!(Face::from_legacy("Unknown"), None);
        for (item, family, _) in LEGACY {
            assert!(crate::families::is_known(family), "{item}: {family}");
        }
    }
}
