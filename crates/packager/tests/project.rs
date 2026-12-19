//! The project file: read, checked, and written back with what it does not know.

use std::path::{Path, PathBuf};

use placewright_packager::project::{self, Outputs, PlaceEntry, DEFAULT_MAX_PLAYERS};

fn parse(text: &str) -> Result<project::Project, project::ProjectError> {
    project::parse(Path::new("game/placewright.toml"), text)
}

/// The error for a file, as the command prints it.
fn error(text: &str) -> String {
    parse(text).unwrap_err().to_string()
}

const GOOD: &str = r#"# The game.
[game]
name = "Two Rooms"
id = 9
key = "keys"
flavour = "sweet"          # not a field: kept

[[places]]
id = 1
file = "Lobby.rbxl"
start = true

[[places]]
id = 2
file = "rooms/Arena.rbxlx"
max-players = 8

[outputs]
standalone = true
server = true
sign = "signtool sign"     # run on the attached exe

[avatar]                   # a later version reads this table
scale = 1
"#;

#[test]
fn a_project_file_is_read_with_every_field() {
    let project = parse(GOOD).unwrap();
    assert_eq!(project.name, "Two Rooms");
    assert_eq!(project.game_id, 9);
    assert_eq!(project.key_folder(), Path::new("game").join("keys"));
    assert_eq!(
        project.places,
        [
            PlaceEntry {
                id: 1,
                file: PathBuf::from("Lobby.rbxl"),
                start: true,
                max_players: DEFAULT_MAX_PLAYERS,
            },
            PlaceEntry {
                id: 2,
                file: PathBuf::from("rooms/Arena.rbxlx"),
                start: false,
                max_players: 8,
            },
        ]
    );
    assert_eq!(project.start_place().id, 1);
    assert_eq!(
        project.outputs,
        Outputs {
            standalone: true,
            client: false,
            server: true,
            browser: false,
            attach: false,
        }
    );
    let notes: Vec<(&str, usize, bool)> = project
        .notes
        .iter()
        .map(|note| (note.field.as_str(), note.line, note.later))
        .collect();
    assert_eq!(notes, [("avatar", 23, true), ("game.flavour", 6, false),]);
    assert_eq!(
        project.sign,
        Some(vec!["signtool".to_owned(), "sign".to_owned()])
    );
}

#[test]
fn the_smallest_project_needs_a_name_and_a_place() {
    let project = parse("[game]\nname = \"G\"\n[[places]]\nid = 0\nfile = \"G.rbxl\"\n").unwrap();
    assert!(project.places[0].start, "one place is the start place");
    assert_eq!(project.outputs, Outputs::default());
    assert_eq!(project.key, PathBuf::from(project::DEFAULT_KEY_FOLDER));
}

#[test]
fn a_bad_project_file_is_refused_naming_the_line_and_what_to_do() {
    let cases: [(&str, &str); 13] = [
        ("", "game/placewright.toml: the project file is empty"),
        (
            "[game\nname = 1",
            "game/placewright.toml:1: this is not TOML",
        ),
        (
            "[[places]]\nid = 1\nfile = \"a.rbxl\"",
            "game/placewright.toml: there is no [game] table",
        ),
        (
            "[game]\nid = 1\n[[places]]\nid = 1\nfile = \"a.rbxl\"",
            "game/placewright.toml:1: [game] has no name. Add one, as name = \"My Game\"",
        ),
        (
            "[game]\nname = 5\n[[places]]\nid = 1\nfile = \"a.rbxl\"",
            "game/placewright.toml:2: game.name must be text in quotes, not integer",
        ),
        (
            "[game]\nname = \"a/b\"\n[[places]]\nid = 1\nfile = \"a.rbxl\"",
            "game/placewright.toml:2: the game's name must not be empty or hold any of",
        ),
        (
            "[game]\nname = \"G\"\n",
            "game/placewright.toml: there is no [[places]] entry",
        ),
        (
            "[game]\nname = \"G\"\n[[places]]\nid = \"one\"\nfile = \"a.rbxl\"",
            "game/placewright.toml:4: places.id must be a whole number from 0 to 4294967295",
        ),
        (
            "[game]\nname = \"G\"\n[[places]]\nid = 1\n[[places]]\nid = 1\nfile = \"b.rbxl\"",
            "game/placewright.toml:3: this place has no file",
        ),
        (
            "[game]\nname = \"G\"\n[[places]]\nid = 1\nfile = \"a.rbxl\"\n[[places]]\nid = 1\nfile = \"b.rbxl\"",
            "game/placewright.toml:7: two places have the id 1",
        ),
        (
            "[game]\nname = \"G\"\n[[places]]\nid = 1\nfile = \"a.rbxl\"\n[[places]]\nid = 2\nfile = \"b.rbxl\"",
            "none is the start place. Add start = true",
        ),
        (
            "[game]\nname = \"G\"\n[[places]]\nid = 1\nfile = \"a.rbxl\"\nmax-players = 0",
            "game/placewright.toml:6: places.max-players must be a whole number from 1 to 700",
        ),
        (
            "[game]\nname = \"G\"\n[[places]]\nid = 1\nfile = \"a.rbxl\"\n[outputs]\nstandalone = false",
            "game/placewright.toml:6: [outputs] asks for nothing to be built",
        ),
    ];
    for (text, expected) in cases {
        let got = error(text);
        assert!(
            got.contains(expected),
            "for {text:?}\n got: {got}\nwant: {expected}"
        );
    }
}

#[test]
fn a_place_file_that_is_not_there_is_named() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("project-missing");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(project::FILE_NAME);
    std::fs::write(
        &file,
        "[game]\nname = \"G\"\n\n[[places]]\nid = 1\nfile = \"Nowhere.rbxl\"\n",
    )
    .unwrap();
    let error = project::read(&file).unwrap_err().to_string();
    assert!(error.contains("placewright.toml:6: the place file `Nowhere.rbxl` is not there"));
    assert!(error.contains("Give its path from the folder the project file is in"));
    let error = project::read(&dir.join("absent.toml"))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("absent.toml: cannot read the project file"),
        "{error}"
    );
}

#[test]
fn a_project_written_back_keeps_what_it_does_not_know() {
    let mut project = parse(GOOD).unwrap();
    project.name = "Three Rooms".to_owned();
    project.places[1].max_players = DEFAULT_MAX_PLAYERS;
    project.places.push(PlaceEntry {
        id: 3,
        file: PathBuf::from("Roof.rbxl"),
        start: false,
        max_players: 4,
    });
    project.outputs.client = true;
    let text = project.to_toml();
    for kept in [
        "# The game.",
        "flavour = \"sweet\"          # not a field: kept",
        "sign = \"signtool sign\"     # run on the attached exe",
        "[avatar]                   # a later version reads this table",
        "scale = 1",
    ] {
        assert!(text.contains(kept), "`{kept}` was lost:\n{text}");
    }
    let again = parse(&text).unwrap();
    assert_eq!(again.name, "Three Rooms");
    assert_eq!(again.places, project.places);
    assert_eq!(again.outputs, project.outputs);
    assert_eq!(again.notes.len(), 2);
    // A field the file gave keeps its place with its new value; a default it did not
    // give is not written.
    assert!(text.contains("max-players = 50\n"), "{text}");
    assert!(text.contains("client = true\n"), "{text}");
    assert!(!text.contains("browser"), "{text}");
    // Unchanged, it is the same text.
    assert_eq!(parse(GOOD).unwrap().to_toml(), GOOD);
}

#[test]
fn a_new_project_is_written_as_a_file_that_reads_back_the_same() {
    let mut new = project::Project::new(PathBuf::from("game/placewright.toml"), "Fresh".into());
    new.places.push(PlaceEntry {
        id: 1,
        file: PathBuf::from("Fresh.rbxl"),
        start: true,
        max_players: 12,
    });
    let text = new.to_toml();
    assert_eq!(
        text,
        "[game]\nname = \"Fresh\"\n\n[[places]]\nid = 1\nfile = \"Fresh.rbxl\"\nmax-players = 12\n"
    );
    let back = parse(&text).unwrap();
    assert_eq!(back.name, "Fresh");
    assert_eq!(back.places, new.places);
    assert_eq!(back.outputs, Outputs::default());
    assert_eq!(back.to_toml(), text);
    assert!(project::check_name("Fresh").is_ok());
    assert!(project::check_name("a/b").is_err());
}
