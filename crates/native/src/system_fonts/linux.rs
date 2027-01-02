//! Asks fontconfig which font it would draw with, by the program that comes with it.

use std::process::{Command, Stdio};

use super::{FontWish, Place};

pub struct Finder;

impl Finder {
    pub fn new() -> Option<Finder> {
        Some(Finder)
    }

    pub fn find(&self, wish: &FontWish) -> Option<Place> {
        let asked = Command::new("fc-match")
            .args(["--format", "%{file}\n%{index}\n%{weight}\n%{slant}\n"])
            .arg(pattern(wish))
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        answer(std::str::from_utf8(&asked.stdout).ok()?)
    }
}

/// What is looked for, as fontconfig writes it.
fn pattern(wish: &FontWish) -> String {
    let characters: Vec<String> = wish
        .text
        .chars()
        .filter(|character| !matches!(character, '\u{200c}' | '\u{200d}' | '\u{fe00}'..='\u{fe0f}'))
        .map(|character| format!("{:x}", u32::from(character)))
        .collect();
    let mut pattern = format!(
        "sans-serif:charset={}:weight={}:slant={}:scalable=true:color=false",
        characters.join(" "),
        // Its own scale, on which 80 is regular and 200 bold.
        match wish.weight {
            0..=349 => 50,
            350..=449 => 80,
            450..=549 => 100,
            550..=649 => 180,
            650..=749 => 200,
            750..=849 => 205,
            _ => 210,
        },
        if wish.italic { 100 } else { 0 },
    );
    // It calls the two ways of writing Chinese by where they are written.
    let language = match &*wish.language {
        "zh-Hans" => "zh-cn",
        "zh-Hant" => "zh-tw",
        language => language,
    };
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
    if !language.is_empty() && language.chars().all(plain) {
        pattern.push_str(":lang=");
        pattern.push_str(language);
    }
    pattern
}

/// Reads what `fc-match` says.
fn answer(said: &str) -> Option<Place> {
    let mut lines = said.lines();
    let file = lines.next().filter(|file| !file.is_empty())?.into();
    let index: u32 = lines.next()?.parse().ok()?;
    let weight = lines.next().and_then(|weight| weight.parse::<f32>().ok());
    let slant = lines.next().and_then(|slant| slant.parse::<f32>().ok());
    Some(Place {
        file,
        // The upper half says which named style of a font that varies.
        index: index & 0xffff,
        weight: if weight.unwrap_or(80.0) >= 180.0 {
            700
        } else {
            400
        },
        italic: slant.unwrap_or(0.0) > 0.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fontconfig_is_asked_in_its_own_words_and_its_answer_read() {
        let wish = FontWish {
            text: "直".to_owned(),
            language: "zh-Hant".to_owned(),
            weight: 700,
            italic: false,
        };
        assert_eq!(
            pattern(&wish),
            "sans-serif:charset=76f4:weight=200:slant=0:scalable=true:color=false:lang=zh-tw"
        );
        let place = answer("/usr/share/fonts/a b.ttc\n65538\n200\n0\n").unwrap();
        assert_eq!(place.file, std::path::Path::new("/usr/share/fonts/a b.ttc"));
        assert_eq!((place.index, place.weight, place.italic), (2, 700, false));
        assert!(answer("").is_none());
    }
}
