//! The themes there are: the editor's own two, and those in the themes folder of its
//! settings, which is looked at again while the editor is open.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::output::Level;
use crate::settings::Preferences;
use crate::theme::{Fault, Theme};

/// How often the folder is looked at, in seconds.
pub const LOOK_EVERY: f64 = 0.5;

/// A file as it was last read.
struct Listed {
    /// When it was written and how long it is: read again when either is another.
    stamp: (Option<SystemTime>, u64),
    /// What it said when it could last be read.
    theme: Option<Theme>,
}

#[derive(Default)]
pub struct Themes {
    folder: Option<PathBuf>,
    /// By path, so that they are always in one order.
    files: BTreeMap<PathBuf, Listed>,
    looked: Option<f64>,
}

impl Themes {
    /// The editor's own themes, with those in a folder. It need not be there.
    pub fn new(folder: Option<PathBuf>) -> Themes {
        Themes {
            folder,
            ..Themes::default()
        }
    }

    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    /// Every theme there is, the editor's own first.
    pub fn all(&self) -> impl Iterator<Item = &Theme> {
        let theirs = self.files.values().filter_map(|file| file.theme.as_ref());
        [Theme::light(), Theme::dark()].into_iter().chain(theirs)
    }

    /// The theme of a name.
    pub fn named(&self, name: &str) -> Option<&Theme> {
        self.all().find(|theme| theme.name() == name)
    }

    /// The theme a person's preferences ask for where the computer's setting is light or
    /// dark. One that is not there is the editor's own.
    pub fn chosen(&self, preferences: &Preferences, dark: bool) -> &Theme {
        let (of_system, own) = match dark {
            true => (&preferences.dark_theme, Theme::dark()),
            false => (&preferences.light_theme, Theme::light()),
        };
        let chosen = preferences.theme.as_ref().unwrap_or(of_system);
        self.named(chosen).unwrap_or(own)
    }

    /// Looks at the folder, if it is time to, and reads what is new in it. Returns what to
    /// say of it. A file that cannot be read keeps the theme it last held.
    pub fn look(&mut self, now: f64) -> Vec<(Level, String)> {
        if self.looked.is_some_and(|at| now - at < LOOK_EVERY) {
            return Vec::new();
        }
        self.looked = Some(now);
        let Some(folder) = &self.folder else {
            return Vec::new();
        };
        let mut found = BTreeMap::new();
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            let is_toml = path.extension().is_some_and(|ending| ending == "toml");
            if let (true, Ok(about)) = (is_toml, entry.metadata()) {
                found.insert(path, (about.modified().ok(), about.len()));
            }
        }
        self.files.retain(|path, _| found.contains_key(path));
        let mut said = Vec::new();
        for (path, stamp) in found {
            let before = self.files.get(&path);
            if before.is_some_and(|file| file.stamp == stamp) {
                continue;
            }
            let read = fs::read_to_string(&path)
                .map_err(|error| Fault {
                    line: None,
                    words: error.to_string(),
                })
                .and_then(|text| Theme::read(&text));
            let name = path.display();
            let theme = match read {
                Ok((theme, warnings)) => {
                    let warnings = warnings.iter();
                    said.extend(warnings.map(|w| (Level::Warning, format!("theme {name}, {w}"))));
                    let others = self.files.iter().filter(|(other, _)| **other != path);
                    let others = others.filter_map(|(_, file)| file.theme.as_ref());
                    let mut others = [Theme::light(), Theme::dark()].into_iter().chain(others);
                    if others.any(|other| other.name() == theme.name()) {
                        let words = format!(
                            "theme {name}: there is another theme named `{}`, which is the one used",
                            theme.name()
                        );
                        said.push((Level::Warning, words));
                    }
                    Some(theme)
                }
                Err(fault) => {
                    let before = before.and_then(|file| file.theme.clone());
                    let kept = match before {
                        Some(_) => "; it stays as it was",
                        None => "",
                    };
                    let words = format!("theme {name} cannot be read, {fault}{kept}");
                    said.push((Level::Error, words));
                    before
                }
            };
            self.files.insert(path, Listed { stamp, theme });
        }
        said
    }
}
