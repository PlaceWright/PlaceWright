//! What instances are called on disk.
//!
//! A file is called what its instance is, where it can be. An instance whose name cannot be
//! a file's, or that an instance before it has, gets another file name, and its real one is
//! the `name` of a small project file, which is the one place Rojo takes a name from for
//! every kind of file it builds.

use std::collections::{HashMap, HashSet};

use crate::rules::by_ending;

/// What Windows keeps for devices, whatever ending follows.
const DEVICES: [&str; 6] = ["con", "prn", "aux", "nul", "conin$", "conout$"];

/// Longer names are cut, so that a path stays within what every system opens.
const LONGEST: usize = 80;

fn is_device(name: &str) -> bool {
    let first = name.split('.').next().unwrap_or_default().trim_end();
    let first = first.to_lowercase();
    let numbered = ["com", "lpt"].iter().any(|port| {
        first.strip_prefix(port).is_some_and(|number| {
            let mut number = number.chars();
            matches!(
                (number.next(), number.next()),
                (Some('0'..='9' | '¹' | '²' | '³'), None)
            )
        })
    });
    numbered || DEVICES.contains(&first.as_str())
}

fn is_forbidden(letter: char) -> bool {
    letter.is_control() || "<>:\"/\\|?*".contains(letter)
}

/// Names that mean something else to Rojo: `init.luau` is its folder.
fn is_special(name: &str) -> bool {
    ["init", "default"].contains(&name.to_lowercase().as_str())
}

/// Whether a file can have the name of an instance, on every system. `ending` is what
/// follows the name, or nothing for a folder.
pub(crate) fn can_be(name: &str, ending: &str) -> bool {
    name.chars().count() <= LONGEST
        && !name.is_empty()
        && !name.starts_with('.')
        && !name.ends_with(['.', ' '])
        && !name.chars().any(is_forbidden)
        && !is_device(name)
        && !is_special(name)
        && keeps(name, ending)
}

/// Whether the name is what is left when the ending is taken off: a module called
/// `Main.server` would be a script called `Main`.
fn keeps(name: &str, ending: &str) -> bool {
    ending.is_empty() || by_ending(&format!("{name}{ending}")).is_some_and(|(_, left)| left == name)
}

/// A name that can be a file's, as near to the instance's as can be.
fn near(name: &str) -> String {
    let changed = |letter| if is_forbidden(letter) { '_' } else { letter };
    let mut near: String = name.chars().take(LONGEST).map(changed).collect();
    if near.ends_with(['.', ' ']) {
        near.pop();
        near.push('_');
    }
    if [".server", ".client", ".plugin"]
        .iter()
        .any(|end| near.ends_with(end))
    {
        near.push('_');
    }
    if near.is_empty() || near.starts_with('.') || is_device(&near) || is_special(&near) {
        near.insert(0, '_');
    }
    near
}

/// What an instance is called on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stem {
    /// The file's name, without its ending.
    pub stem: String,
    /// A name for the file in the folder that is called `stem`, where the instance's own
    /// name has to be kept inside a project file. None where the file's name is the
    /// instance's.
    pub within: Option<String>,
}

/// Names the files of one folder, from each instance's name and its file's ending. Those of
/// one name are told apart by `~2`, `~3` and so on, in their order, which is also the order
/// the files are read in. The names of `taken`, in small letters, are of what is there.
pub(crate) fn stems_beside(children: &[(&str, &str)], mut taken: HashSet<String>) -> Vec<Stem> {
    let mut changed = HashSet::new();
    let mut is_own = |name: &str, ending: &str| {
        let key = name.to_lowercase();
        // Once one of a name is changed, so are those after it, to stay in order.
        let own = can_be(name, ending) && !changed.contains(&key) && taken.insert(key.clone());
        if !own {
            changed.insert(key);
        }
        own
    };
    let own: Vec<bool> = children
        .iter()
        .map(|(name, ending)| is_own(name, ending))
        .collect();
    let mut nears: HashMap<String, usize> = HashMap::new();
    let others = children.iter().zip(&own).filter(|(_, own)| !**own);
    for ((name, _), _) in others {
        *nears.entry(near(name).to_lowercase()).or_default() += 1;
    }
    // Every number of one name has as many digits, since they are put in order as text.
    let width = |count: usize| (count + 1).to_string().len();
    let mut next: HashMap<String, usize> = HashMap::new();
    let mut stems = Vec::new();
    for ((name, _), own) in children.iter().zip(own) {
        if own {
            let stem = (*name).to_owned();
            stems.push(Stem { stem, within: None });
            continue;
        }
        let near = near(name);
        let key = near.to_lowercase();
        let width = width(nears.get(&key).copied().unwrap_or_default());
        let number = next.entry(key).or_insert(1);
        let stem = loop {
            let stem = match *number {
                1 => near.clone(),
                number => format!("{near}~{number:0width$}"),
            };
            *number += 1;
            if taken.insert(stem.to_lowercase()) {
                break stem;
            }
        };
        stems.push(Stem {
            stem,
            within: Some(near),
        });
    }
    stems
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stems(children: &[(&str, &str)]) -> Vec<Stem> {
        stems_beside(children, HashSet::new())
    }

    fn named(names: &[&str], ending: &str) -> Vec<String> {
        let children: Vec<_> = names.iter().map(|name| (*name, ending)).collect();
        stems(&children).into_iter().map(|stem| stem.stem).collect()
    }

    #[test]
    fn names_that_clash_are_numbered_in_order() {
        assert_eq!(
            named(&["Coin", "coin", "Coin", "Coin~2"], ".model.json"),
            ["Coin", "coin~3", "Coin~4", "Coin~2"]
        );
        let many = named(&["Coin"; 12], ".model.json");
        assert_eq!(many[1], "Coin~02");
        assert_eq!(many[11], "Coin~12");
        assert!(many.windows(2).all(|two| {
            let [a, b] = [0, 1].map(|at| format!("{}.model.json", two[at]));
            a < b
        }));
    }

    #[test]
    fn names_no_file_can_have_are_changed() {
        for (name, stem) in [
            ("a/b", "a_b"),
            ("", "_"),
            ("Con", "_Con"),
            ("com1.part", "_com1.part"),
            ("LPT²", "_LPT²"),
            ("end.", "end_"),
            ("end ", "end_"),
            (".git", "_.git"),
            ("init", "_init"),
            ("Default", "_Default"),
            ("a\nb", "a_b"),
        ] {
            assert_eq!(named(&[name], ".model.json"), [stem], "{name:?}");
        }
        for fine in [
            "Console", "a.b", " a", "é", "$x", "COM10", "x.server", "100%",
        ] {
            assert_eq!(named(&[fine], ".model.json"), [fine]);
        }
        assert_eq!(named(&["Main.server"], ".luau"), ["Main.server_"]);
        assert_eq!(named(&["Main.server"], ".server.luau"), ["Main.server"]);
        assert_eq!(named(&["Main.server"], ""), ["Main.server"]);
        let long = "x".repeat(300);
        assert_eq!(named(&[&long], ""), ["x".repeat(80)]);
    }
}
