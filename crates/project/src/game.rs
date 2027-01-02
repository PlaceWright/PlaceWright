//! A game's `placewright.toml` as a program that plays the game from its source reads it:
//! which places it has, and no more. What is wrong with the rest of the file is the
//! packager's to say.

use std::path::{Path, PathBuf};

use toml_edit::{DocumentMut, Item};

use crate::open::{alone, line_of, Alone, GAME_FILE};
use crate::Problem;

/// The id of a game's one place when the file does not say.
const ONLY_ID: u64 = 1;

/// The id of one of several places that the file gives none. Nothing can go to it.
const NO_ID: u64 = 0;

/// A game played from its source.
#[derive(Clone, Debug)]
pub struct Game {
    /// 0 where the file does not say.
    pub id: u64,
    /// Its places, in the file's order: one at least.
    pub places: Vec<GamePlace>,
    /// Which of them players start in.
    pub start: usize,
}

/// One place of a [`Game`].
#[derive(Clone, Debug)]
pub struct GamePlace {
    /// 0 where the file does not say, and it is one of several.
    pub id: u64,
    /// The most players a server of it takes, where the file says.
    pub most_players: Option<usize>,
    pub alone: Alone,
}

/// The `placewright.toml` a path names: that file, or the one in that folder. None for a
/// place by itself.
pub fn game_file(path: &Path) -> Option<PathBuf> {
    if path.extension().is_some_and(|ending| ending == "toml") {
        return Some(path.to_owned());
    }
    let inside = path.join(GAME_FILE);
    inside.is_file().then_some(inside)
}

/// Reads which places a game has.
pub fn game(file: &Path) -> Result<Game, Problem> {
    let wrong = |line, what: &str, fix: &str| Problem::new(file, line, what, fix);
    let text = std::fs::read_to_string(file).map_err(|why| {
        wrong(
            None,
            &format!("it cannot be read: {why}"),
            "Check that the file is there",
        )
    })?;
    let document: DocumentMut = text.parse().map_err(|why: toml_edit::TomlError| {
        let line = line_of(&text, why.span());
        wrong(
            line,
            &format!("it is not TOML: {}", why.message()),
            "Correct it there",
        )
    })?;
    let folder = file.parent().unwrap_or(Path::new(""));
    let number = |item: Option<&Item>| item.and_then(Item::as_integer);
    let number = |item| number(item).and_then(|n| u64::try_from(n).ok());
    let listed = document.get("places").and_then(Item::as_array_of_tables);
    let only = listed.is_some_and(|all| all.len() == 1);
    let mut places = Vec::new();
    let mut start = None;
    for entry in listed.into_iter().flatten() {
        let Some(path) = entry.get("file").and_then(Item::as_str) else {
            let what = "a [[places]] entry has no `file`";
            return Err(wrong(None, what, "Name its place file or its folder there"));
        };
        let mut alone = alone(&folder.join(path));
        // Another place of the game may be of the same folder.
        let world = entry.get("world").and_then(Item::as_str);
        alone.world = world.map(|world| folder.join(world));
        if entry.get("start").and_then(Item::as_bool) == Some(true) {
            start.get_or_insert(places.len());
        }
        let id = number(entry.get("id"));
        let id = id.or(only.then_some(ONLY_ID)).unwrap_or(NO_ID);
        let most = number(entry.get("max-players"));
        places.push(GamePlace {
            id,
            most_players: most.and_then(|most| usize::try_from(most).ok()),
            alone,
        });
    }
    if places.is_empty() {
        let what = "it has no [[places]] entry, so the game has no place";
        return Err(wrong(None, what, "Add one for each place"));
    }
    let id = document.get("game").and_then(|game| game.get("id"));
    Ok(Game {
        id: number(id).unwrap_or(0),
        places,
        start: start.unwrap_or(0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_places_of_one_folder_have_each_its_own_world() {
        let folder = std::env::temp_dir().join(format!("pw-game-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join(GAME_FILE);
        let write = |text: &str| std::fs::write(&file, text).unwrap();
        write(
            "[game]\nid = 7\n[[places]]\nid = 11\nfile = \"code\"\nworld = \"one.rbxlx\"\n\
             [[places]]\nid = 12\nfile = \"code\"\nworld = \"two.rbxlx\"\nstart = true\n\
             max-players = 6\n",
        );
        let read = game(&game_file(&folder).unwrap()).unwrap();
        assert_eq!((read.id, read.start), (7, 1));
        let world = |n: usize| read.places[n].alone.world.clone().unwrap();
        assert_eq!(world(0), folder.join("one.rbxlx"));
        assert_eq!(world(1), folder.join("two.rbxlx"));
        assert_eq!(read.places[1].most_players, Some(6));
        write("[[places]]\nfile = \"a.rbxl\"\n");
        assert_eq!(game(&file).unwrap().places[0].id, ONLY_ID);
        // One with no id yet can be played all the same, and a wrong line is named.
        write("[[places]]\nfile = \"a.rbxl\"\n[[places]]\nid = 2\nfile = \"b.rbxl\"\n");
        let ids = game(&file)
            .unwrap()
            .places
            .into_iter()
            .map(|place| place.id);
        assert_eq!(ids.collect::<Vec<_>>(), [NO_ID, 2]);
        write("[game]\nid = \n");
        assert!(game(&file).unwrap_err().to_string().contains(":2"));
        assert!(game_file(&folder.join("a.rbxl")).is_none());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
