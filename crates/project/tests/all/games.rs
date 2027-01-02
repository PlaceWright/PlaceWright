//! What a path is of, and games made from place files, from Rojo projects and from nothing.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use placewright_classdata::class_db;
use placewright_project::game::{
    add, begin, bring_in, game_name, import, look_at, repository, start_place, ways, Given, Where,
};
use placewright_project::read;
use placewright_testkit::places;

use crate::round_trip::read_back;

const PLACE: &str = r#"{"name": "Yard", "tree": {"$className": "DataModel", "Workspace": {}}}"#;
const MODEL: &str = r#"{"name": "Kit", "tree": {"$className": "Folder"}}"#;

/// A folder outside every repository, gone when the test is over.
struct Outside(PathBuf);

impl Outside {
    fn new() -> Outside {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("placewright-games-{}-{n}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(&folder).unwrap();
        assert_eq!(repository(&folder), None, "the test needs a folder in none");
        Outside(folder)
    }

    fn write(&self, files: &[(&str, &str)]) {
        for (file, text) in files {
            let path = self.0.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
    }

    fn at(&self, path: &str) -> PathBuf {
        self.0.join(path)
    }

    /// Every file, by its path with `/`.
    fn files(&self) -> BTreeMap<String, Vec<u8>> {
        let mut found = BTreeMap::new();
        let mut waiting = vec![self.0.clone()];
        while let Some(folder) = waiting.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    waiting.push(path);
                } else {
                    let name = path.strip_prefix(&self.0).unwrap().to_string_lossy();
                    found.insert(name.replace('\\', "/"), fs::read(&path).unwrap());
                }
            }
        }
        found
    }
}

impl Drop for Outside {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn project(path: &Path) -> PathBuf {
    match look_at(path).unwrap() {
        Given::Project(project) => project,
        other => panic!("{other:?}"),
    }
}

/// Makes a game the best way, and wants that nothing but its file was written.
fn made(outside: &Outside, rojo: &str, to: Where, folder: &str) -> Vec<Where> {
    let all = ways(&project(&outside.at(rojo)));
    let way = &all[0];
    assert_eq!((way.to, &way.folder), (to, &outside.at(folder)), "{rojo}");
    assert_eq!(way.moves().unwrap(), []);
    let mut before = outside.files();
    let game = way.make(&way.name()).unwrap();
    let place = look_at(&outside.at(rojo)).unwrap();
    assert!(matches!(place, Given::Game { game: of, .. } if of == game));
    read_back(&start_place(&game).unwrap());
    let file = game.strip_prefix(&outside.0).unwrap().to_string_lossy();
    let file = file.replace('\\', "/");
    before.insert(file.clone(), fs::read(&game).unwrap());
    assert_eq!(outside.files(), before);
    fs::remove_file(game).unwrap();
    all.into_iter().map(|way| way.to).collect()
}

#[test]
fn the_folder_above_a_rojo_project_becomes_the_game_where_it_can() {
    let lobby = ("lobby/default.project.json", PLACE);
    // No git, and nothing beside it but other projects.
    let game = Outside::new();
    game.write(&[lobby, ("arena/default.project.json", PLACE)]);
    let both = [Where::Above, Where::Beside];
    assert_eq!(made(&game, "lobby", Where::Above, ""), both);

    // In `places`, the folder above that.
    let game = Outside::new();
    game.write(&[("harbour/places/lobby/default.project.json", PLACE)]);
    let above = made(&game, "harbour/places/lobby", Where::Above, "harbour");
    assert_eq!(above, both);

    // In one repository, whatever else is in it. `.git` is a file in a worktree.
    for git in ["repo/.git/HEAD", "repo/.git"] {
        let game = Outside::new();
        game.write(&[
            ("repo/lobby/default.project.json", PLACE),
            ("repo/notes.txt", "notes"),
            (git, "git"),
        ]);
        let above = made(&game, "repo/lobby", Where::Above, "repo");
        assert_eq!(above, both);
    }

    // At the top of its repository, or with its `places` there, it is left as it is.
    for (rojo, git) in [
        ("lobby", "lobby/.git/HEAD"),
        ("places/lobby", "places/.git"),
    ] {
        let game = Outside::new();
        game.write(&[
            (&format!("{rojo}/default.project.json"), PLACE),
            (git, "git"),
        ]);
        assert_eq!(made(&game, rojo, Where::Beside, rojo), [Where::Beside]);
    }
}

#[test]
fn a_rojo_folder_among_other_things_is_moved_if_wanted_or_left() {
    let outside = Outside::new();
    outside.write(&[
        ("work/letter.txt", "dear"),
        ("work/yard/default.project.json", PLACE),
        ("work/yard/src/Main.server.luau", "print(1)"),
        ("work/yard/places/old.txt", "old"),
    ]);
    let all = ways(&project(&outside.at("work/yard")));
    let kinds: Vec<Where> = all.iter().map(|way| way.to).collect();
    assert_eq!(kinds, [Where::Moved, Where::Beside]);
    let way = &all[0];
    let to = outside.at("work/yard/places/yard");
    let moves: Vec<_> = ["default.project.json", "places", "src"]
        .map(|name| (outside.at("work/yard").join(name), to.join(name)))
        .into();
    assert_eq!(way.moves().unwrap(), moves);
    let before = outside.files();

    // A file held open on Windows cannot be moved, and then nothing is.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let held = outside.at("work/yard/src/Main.server.luau");
        let mut options = fs::OpenOptions::new();
        let held = options.read(true).share_mode(0).open(held).unwrap();
        let why = way.make("Yard").unwrap_err().to_string();
        assert!(why.contains("Everything is where it was"), "{why}");
        drop(held);
        assert_eq!(outside.files(), before);
        assert!(!outside.at("work/yard/.placewright-moving").exists());
    }

    let game = way.make("Yard").unwrap();
    assert_eq!(game, outside.at("work/yard/placewright.toml"));
    assert_eq!(game_name(&game), "Yard");
    let mut after = outside.files();
    assert!(after.remove("work/yard/placewright.toml").is_some());
    let moved = before.into_iter().map(|(name, bytes)| {
        let name = match name.strip_prefix("work/yard/") {
            Some(rest) => format!("work/yard/places/yard/{rest}"),
            None => name,
        };
        (name, bytes)
    });
    assert_eq!(after, moved.collect());
    read_back(&start_place(&game).unwrap());
}

#[test]
fn a_rojo_project_in_a_games_folder_is_of_that_game() {
    let outside = Outside::new();
    outside.write(&[
        (
            "placewright.toml",
            "# ours\n[game]\nname = \"Two\"\n\n[[places]]\nfile = \"places/a\"\nstart = true\n",
        ),
        ("places/a/default.project.json", PLACE),
        ("places/b/default.project.json", PLACE),
        ("shared/kit/default.project.json", MODEL),
        ("assets/1.png", ""),
    ]);
    let game = outside.at("placewright.toml");
    let of = |path: &str| look_at(&outside.at(path)).unwrap();
    let start = Given::Game {
        game: game.clone(),
        place: outside.at("places/a"),
    };
    // Its folder, its file, a folder in it, its place, and what its places share.
    for path in ["", "placewright.toml", "assets", "places/a", "shared/kit"] {
        assert_eq!(of(path), start, "{path}");
    }
    let project = outside.at("places/b/default.project.json");
    let unlisted = Given::Unlisted {
        game: game.clone(),
        project: project.clone(),
    };
    assert_eq!(of("places/b"), unlisted);
    add(&game, &project).unwrap();
    // It opens at that place, though it is not the start place.
    let given = of("places/b");
    assert!(matches!(given, Given::Game { place, .. } if place == project));
    let text = fs::read_to_string(&game).unwrap();
    assert!(text.starts_with("# ours\n[game]"), "{text}");
    for line in [
        "id = 1",
        "id = 2",
        "file = \"places/b/default.project.json\"",
    ] {
        assert_eq!(text.lines().filter(|it| *it == line).count(), 1, "{text}");
    }
    assert_eq!(start_place(&game).unwrap(), outside.at("places/a"));
}

#[test]
fn what_no_project_can_be_made_of_is_refused_with_the_reason() {
    let outside = Outside::new();
    outside.write(&[
        ("kit/default.project.json", MODEL),
        ("two/a.project.json", PLACE),
        ("two/b.project.json", PLACE),
        ("one/a.project.json", PLACE),
        ("letter.txt", "dear"),
    ]);
    fs::create_dir(outside.at("nothing")).unwrap();
    let why = |path: &str| look_at(&outside.at(path)).unwrap_err().to_string();
    assert!(why("kit").contains("a model and not a place"));
    assert!(why("two").contains("several"));
    assert!(why("letter.txt").contains("not a project"));
    let one = Given::Project(outside.at("one/a.project.json"));
    assert_eq!(look_at(&outside.at("one")).unwrap(), one);
    let empty = |path: &str| look_at(&outside.at(path)).unwrap();
    assert_eq!(empty("nothing"), Given::Folder { empty: true });
    assert_eq!(empty(""), Given::Folder { empty: false });
}

#[test]
fn a_place_file_is_imported_into_an_empty_folder_and_stays_as_it_is() {
    let outside = Outside::new();
    let bytes = fs::read(places::path(places::BASEPLATE)).unwrap();
    fs::write(outside.at("Lobby.rbxlx"), &bytes).unwrap();
    outside.write(&[("assets/7.txt", "seven"), ("full/letter.txt", "dear")]);
    let place = outside.at("Lobby.rbxlx");
    assert_eq!(look_at(&place).unwrap(), Given::PlaceFile(place.clone()));
    let classes = class_db();
    let assets = outside.at("assets");
    let into = |folder: &str| import(&place, Some(&assets), &outside.at(folder), &classes);
    assert!(into("full").is_err());
    let game = into("lobby").unwrap().game;
    assert_eq!(game_name(&game), "Lobby");
    assert_eq!(fs::read(&place).unwrap(), bytes);
    assert!(outside.at("lobby/assets/7.txt").is_file());
    let model = read_back(&start_place(&game).unwrap()).model;
    let world = model.service("Workspace").unwrap();
    assert!(model
        .find_first_child(world, "Baseplate")
        .unwrap()
        .is_some());

    // One that is no place leaves nothing behind.
    outside.write(&[("bad.rbxlx", "<roblox version=\"4\"><Item")]);
    fs::create_dir(outside.at("there")).unwrap();
    for to in ["bad", "there"] {
        let to = outside.at(to);
        assert!(import(&outside.at("bad.rbxlx"), None, &to, &classes).is_err());
    }
    assert!(!outside.at("bad").exists());
    assert_eq!(fs::read_dir(outside.at("there")).unwrap().count(), 0);
}

#[test]
fn a_place_file_of_a_game_is_brought_in_as_a_folder() {
    let outside = Outside::new();
    let bytes = fs::read(places::path(places::BASEPLATE)).unwrap();
    fs::write(outside.at("lobby.rbxlx"), &bytes).unwrap();
    fs::write(outside.at("world.rbxlx"), &bytes).unwrap();
    outside.write(&[
        (
            "placewright.toml",
            "[game]\nname = \"Two\"\n\n[[places]]\nid = 7\nfile = \"lobby.rbxlx\" # old\n\
             start = true\n\n[[places]]\nid = 8\nfile = \"code\"\nworld = \"world.rbxlx\"\n",
        ),
        ("code/default.project.json", PLACE),
    ]);
    let (game, lobby) = (outside.at("placewright.toml"), outside.at("lobby.rbxlx"));
    let of_game = |place: PathBuf| Given::Game {
        game: game.clone(),
        place,
    };
    assert_eq!(look_at(&lobby).unwrap(), of_game(lobby.clone()));
    // The file a place's world is from is that place.
    let world = look_at(&outside.at("world.rbxlx")).unwrap();
    assert_eq!(world, of_game(outside.at("code")));
    let (place, _) = bring_in(&game, &lobby, &class_db()).unwrap();
    assert_eq!(place, outside.at("places/lobby/default.project.json"));
    assert_eq!(start_place(&game).unwrap(), place);
    assert_eq!(fs::read(&lobby).unwrap(), bytes);
    assert!(fs::read_to_string(&game).unwrap().contains("id = 7"));
    read_back(&place);
    assert_eq!(look_at(&lobby).unwrap(), Given::PlaceFile(lobby.clone()));
}

#[test]
fn a_new_game_has_ground_and_a_start() {
    let outside = Outside::new();
    let game = begin(&outside.at("Harbour Run"), &class_db()).unwrap();
    assert!(game.notes.is_empty(), "{:?}", game.notes);
    assert_eq!(game_name(&game.game), "Harbour Run");
    let place = start_place(&game.game).unwrap();
    assert!(read(&place).unwrap().is_place());
    let model = read_back(&place).model;
    let world = model.service("Workspace").unwrap();
    for name in ["Ground", "Start"] {
        assert!(model.find_first_child(world, name).unwrap().is_some());
    }
}
