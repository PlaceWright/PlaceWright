//! The project file: read, checked, and written back with what it does not know.

use std::path::{Path, PathBuf};

use placewright_packager::project::{self, Avatar, Outputs, PlaceEntry, DEFAULT_MAX_PLAYERS};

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

[avatar]                   # how players look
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
                world: None,
                start: true,
                max_players: DEFAULT_MAX_PLAYERS,
            },
            PlaceEntry {
                id: 2,
                file: PathBuf::from("rooms/Arena.rbxlx"),
                world: None,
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
            standalone_windows: true,
            standalone_linux: true,
            standalone_android: false,
            client: false,
            client_windows: true,
            client_linux: true,
            client_android: false,
            server: true,
            server_windows: true,
            server_linux: true,
            browser: false,
            attach: false,
        }
    );
    let notes: Vec<(&str, usize, bool)> = project
        .notes
        .iter()
        .map(|note| (note.field.as_str(), note.line, note.later))
        .collect();
    assert_eq!(
        notes,
        [("game.flavour", 6, false), ("avatar.scale", 24, false)]
    );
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
            "game/placewright.toml:4: places.id must be a whole number from 1 to 9007199254740991",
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
fn a_places_id_may_be_any_real_one_and_only_one_place_may_leave_it_out() {
    let game = |places: &str| format!("[game]\nname = \"G\"\nid = 9007199254740991\n{places}");
    let place = |id: &str, file: &str| format!("[[places]]\n{id}file = \"{file}\"\n");
    let one = game(&place("", "a.rbxl"));
    let project = parse(&one).unwrap();
    assert_eq!((project.places[0].id, project.game_id), (1, (1 << 53) - 1));
    assert_eq!(project.to_toml(), one, "the id is not written unasked");

    let start = "start = true\n";
    let two = |a: &str, b: &str| game(&(place(a, "a.rbxl") + start + &place(b, "b.rbxl")));
    let text = two("id = 9007199254740991\n", "id = 70000000000001\n");
    let project = parse(&text).unwrap();
    assert_eq!(project.places[1].id, 70_000_000_000_001);
    assert_eq!(project.to_toml(), text);

    let missing = error(&two("id = 5\n", ""));
    assert!(missing.contains(":8: this place has no id"), "{missing}");
    assert!(missing.contains("placewright-cli check"), "{missing}");
    for wrong in ["id = 0\n", "id = 9007199254740992\n"] {
        assert!(error(&two("id = 5\n", wrong))
            .contains(":9: places.id must be a whole number from 1 to 9007199254740991"));
    }
}

#[test]
fn a_project_whose_places_have_no_ids_yet_is_read_to_be_told_them() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("project-unfinished");
    std::fs::create_dir_all(&folder).unwrap();
    for name in ["A.rbxlx", "B.rbxlx"] {
        std::fs::write(folder.join(name), "<roblox version=\"4\"></roblox>").unwrap();
    }
    let file = folder.join(project::FILE_NAME);
    let text = "[game]\nname = \"G\"\n\n[[places]]\nfile = \"A.rbxlx\"\nstart = true\n\n\
                [[places]]\nfile = \"B.rbxlx\"\n";
    std::fs::write(&file, text).unwrap();
    assert!(project::read(&file).is_err());
    let mut unfinished = project::read_unfinished(&file).unwrap();
    assert!(unfinished.places.iter().all(|p| p.id == project::NO_ID));
    assert_eq!(unfinished.to_toml(), text);
    unfinished.places[0].id = 5;
    unfinished.places[1].id = 6;
    let ids: Vec<u64> = parse(&unfinished.to_toml())
        .unwrap()
        .places
        .iter()
        .map(|place| place.id)
        .collect();
    assert_eq!(ids, [5, 6]);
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
        world: None,
        start: false,
        max_players: 4,
    });
    project.outputs.client = true;
    let text = project.to_toml();
    for kept in [
        "# The game.",
        "flavour = \"sweet\"          # not a field: kept",
        "sign = \"signtool sign\"     # run on the attached exe",
        "[avatar]                   # how players look",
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
        world: None,
        start: true,
        max_players: 12,
    });
    let text = new.to_toml();
    assert_eq!(
        text,
        "[game]\nname = \"Fresh\"\n\n[[places]]\nfile = \"Fresh.rbxl\"\nmax-players = 12\n"
    );
    let back = parse(&text).unwrap();
    assert_eq!(back.name, "Fresh");
    assert_eq!(back.places, new.places);
    assert_eq!(back.outputs, Outputs::default());
    assert_eq!(back.to_toml(), text);
    assert!(project::check_name("Fresh").is_ok());
    assert!(project::check_name("a/b").is_err());
}

#[test]
fn the_path_of_ffmpeg_is_read_written_and_cleared() {
    let start = "[game]\nname = \"G\"\n\n[[places]]\nid = 1\nfile = \"G.rbxl\"\n";
    let text = format!("{start}\n[assets]\nffmpeg = \"C:/tools/ffmpeg.exe\"   # ours\n");
    let mut project = parse(&text).unwrap();
    assert_eq!(project.ffmpeg, Some(PathBuf::from("C:/tools/ffmpeg.exe")));
    assert!(project.notes.is_empty(), "{:?}", project.notes);
    assert_eq!(project.to_toml(), text);
    project.ffmpeg = None;
    assert!(!project.to_toml().contains("ffmpeg"));
    let mut plain = parse(start).unwrap();
    plain.ffmpeg = Some(PathBuf::from("bin/ffmpeg"));
    assert_eq!(parse(&plain.to_toml()).unwrap().ffmpeg, plain.ffmpeg);
    let empty = parse(&format!("{start}\n[assets]\nffmpeg = \"\"\n")).unwrap_err();
    assert!(empty.message.contains("assets.ffmpeg is empty"), "{empty}");
}

#[test]
fn how_players_look_is_read_and_written() {
    let start = "[game]\nname = \"G\"\n\n[[places]]\nid = 1\nfile = \"G.rbxl\"\n";
    assert_eq!(parse(start).unwrap().avatar, Avatar::default());
    let text = format!(
        "{start}\n[avatar]\nsize = false   # one size\neveryone = 12\n\
         hair = [2000001, 2000002]\naccessories = [2000003]\n"
    );
    let mut project = parse(&text).unwrap();
    assert!(project.notes.is_empty(), "{:?}", project.notes);
    let [hair, _, _, _, accessories] = &project.avatar.offered;
    assert_eq!((hair.len(), accessories.as_slice()), (2, &[2_000_003][..]));
    assert_eq!(project.avatar.everyone, Some(12));
    assert!(project.avatar.choose && project.avatar.colors && !project.avatar.size);
    assert_eq!(project.to_toml(), text);
    project.avatar.choose = false;
    project.avatar.everyone = None;
    let written = project.to_toml();
    assert!(written.contains("choose = false") && !written.contains("everyone"));
    assert_eq!(parse(&written).unwrap().avatar, project.avatar);
    let wrong = |line: &str| {
        let text = format!("{start}\n[avatar]\n{line}\n");
        parse(&text).unwrap_err().message
    };
    assert!(wrong("hair = 5").contains("avatar.hair must be a list"));
    assert!(wrong("everyone = 0").contains("avatar.everyone"));
    assert!(wrong("choose = 1").contains("avatar.choose must be true or false"));
}

#[test]
fn the_icon_and_where_saves_go_are_read_written_and_cleared() {
    let text = "[game]\nname = \"G\"\nicon = \"art/icon.png\"   # the game's icon\n\
                saves = \"data\"\n\n[[places]]\nid = 1\nfile = \"G.rbxl\"\n";
    let mut project = parse(text).unwrap();
    assert_eq!(project.icon, Some(PathBuf::from("art/icon.png")));
    assert_eq!(project.saves.as_deref(), Some("data"));
    assert_eq!(project.saves_folder(), "data");
    assert!(project.notes.is_empty(), "{:?}", project.notes);
    assert_eq!(project.to_toml(), text);
    project.icon = Some(PathBuf::from("other.png"));
    project.saves = None;
    let changed = project.to_toml();
    assert!(
        changed.contains("icon = \"other.png\"   # the game's icon"),
        "{changed}"
    );
    assert!(!changed.contains("saves"), "{changed}");
    assert_eq!(parse(&changed).unwrap().saves_folder(), "save");
    assert!(
        error("[game]\nname = \"G\"\nicon = \"\"\n[[places]]\nid = 1\nfile = \"G.rbxl\"\n")
            .contains("game.icon is empty")
    );
}

#[test]
fn the_translations_are_read_written_and_looked_for() {
    let text = "[game]\nname = \"G\"\ntranslations = \"words.csv\"\n\n\
                [[places]]\nid = 1\nfile = \"G.rbxl\"\n";
    let mut project = parse(text).unwrap();
    assert_eq!(project.translations, Some(PathBuf::from("words.csv")));
    assert!(project.notes.is_empty(), "{:?}", project.notes);
    assert_eq!(project.to_toml(), text);
    project.translations = None;
    assert!(!project.to_toml().contains("translations"));
    assert!(error(&text.replace("words.csv", "")).contains("game.translations is empty"));

    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("project-translations");
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join(project::FILE_NAME);
    std::fs::write(&file, text).unwrap();
    let why = project::read(&file).unwrap_err();
    assert_eq!(why.line, Some(3));
    let words = "the translations file `words.csv` is not there";
    assert!(why.message.contains(words), "{why}");
}

#[test]
fn how_the_games_window_is_is_read_and_written() {
    let places = "[game]\nname = \"G\"\n\n[[places]]\nfile = \"G.rbxl\"\n";
    let mut project = parse(places).unwrap();
    assert!(!project.options.hide_core_menu && project.options.fullscreen);
    assert!(project.options.landscape);
    // The defaults are not written unasked.
    assert_eq!(project.to_toml(), places);
    project.options.hide_core_menu = true;
    project.options.fullscreen = false;
    project.options.landscape = false;
    let changed = project.to_toml();
    assert!(
        changed
            .contains("[options]\nhide-core-menu = true\nfullscreen = false\nlandscape = false\n"),
        "{changed}"
    );
    let back = parse(&changed).unwrap();
    assert_eq!(back.options, project.options);
    assert!(back.notes.is_empty(), "{:?}", back.notes);
    assert_eq!(back.to_toml(), changed);
    let wrong = format!("{places}\n[options]\nfullscreen = \"yes\"\n");
    assert!(error(&wrong).contains("options.fullscreen must be true or false"));
}

#[test]
fn how_players_log_in_is_read_and_written_and_one_way_is_needed() {
    let places = "[game]\nname = \"G\"\n\n[[places]]\nfile = \"G.rbxl\"\n";
    let mut project = parse(places).unwrap();
    assert_eq!(project.logins.words(), ["guest"]);
    assert_eq!(project.to_toml(), places);
    project.logins.guest = false;
    project.logins.google = true;
    project.logins.email = true;
    project.logins.google_client = Some("id.example".to_owned());
    let changed = project.to_toml();
    assert!(
        changed.contains(
            "[login]\nguest = false\ngoogle = true\nemail = true\n\
             google-client = \"id.example\"\n"
        ),
        "{changed}"
    );
    let back = parse(&changed).unwrap();
    assert_eq!(back.logins, project.logins);
    assert!(back.notes.is_empty(), "{:?}", back.notes);
    assert_eq!(back.to_toml(), changed);
    let wrong = |login: &str| error(&format!("{places}\n[login]\n{login}\n"));
    assert!(wrong("guest = false").contains("players need a way to log in"));
    assert!(wrong("google = true").contains("needs the game's OAuth client id"));
    assert!(wrong("google-client = \"a b\"").contains("one word"));
    let browser = "guest = false\ngoogle = true\ngoogle-client = \"a\"\n\n\
                   [outputs]\nserver = true\nbrowser = true";
    assert!(wrong(browser).contains("players in a browser would have no way"));
    let android = "guest = false\ngoogle = true\ngoogle-client = \"a\"\n\n\
                   [outputs]\nstandalone-android = true\n\n\
                   [android]\nstandalone-app-id = \"a.b\"";
    assert!(wrong(android).contains("players on Android would have no way"));
}

#[test]
fn whether_the_game_has_a_chat_and_a_player_list_is_read_and_written() {
    let places = "[game]\nname = \"G\"\n\n[[places]]\nfile = \"G.rbxl\"\n";
    let mut project = parse(places).unwrap();
    assert!(project.options.chat && project.options.player_list);
    for (chat, player_list, written) in [
        (false, true, "[options]\nchat = false\n"),
        (true, false, "[options]\nplayer-list = false\n"),
        (
            false,
            false,
            "[options]\nchat = false\nplayer-list = false\n",
        ),
    ] {
        project.options.chat = chat;
        project.options.player_list = player_list;
        let text = project.to_toml();
        assert!(text.ends_with(written), "{text}");
        let mut back = parse(&text).unwrap();
        assert_eq!(back.options, project.options);
        assert!(back.notes.is_empty(), "{:?}", back.notes);
        assert_eq!(back.to_toml(), text);
        // Turned on again, a field the file gives keeps its place.
        back.options.chat = true;
        back.options.player_list = true;
        let on = back.to_toml();
        assert_eq!(on, text.replace("false", "true"));
        assert_eq!(parse(&on).unwrap().options, back.options);
    }
    for field in ["chat", "player-list"] {
        let wrong = format!("{places}\n[options]\n{field} = 1\n");
        let says = format!("options.{field} must be true or false");
        assert!(error(&wrong).contains(&says));
    }
}

#[test]
fn where_players_keep_saves_and_the_version_are_read_written_and_checked() {
    use placewright_pack::Saves;

    let text = "[game]\nname = \"G\"\nplayer-saves = \"./saves\"   # portable\n\
                version = \"2.1\"\n\n[[places]]\nid = 1\nfile = \"G.rbxl\"\n";
    let mut project = parse(text).unwrap();
    assert_eq!(project.player_saves, Some(Saves::Beside("saves".into())));
    assert_eq!(project.version(), "2.1");
    assert!(project.notes.is_empty(), "{:?}", project.notes);
    assert_eq!(project.to_toml(), text);
    project.player_saves = Some(Saves::Data("Studio/G".into()));
    project.version = None;
    let changed = project.to_toml();
    assert!(
        changed.contains("player-saves = \"Studio/G\"   # portable"),
        "{changed}"
    );
    let back = parse(&changed).unwrap();
    assert_eq!(back.player_saves, Some(Saves::Data("Studio/G".into())));
    assert_eq!(back.version(), project::DEFAULT_VERSION);
    project.player_saves = None;
    assert!(!project.to_toml().contains("player-saves"));

    for wrong in [
        "", "./", "a//b", "../up", "./a/..", "C:/games", "a\\b", "what?",
    ] {
        assert!(project::check_player_saves(wrong).is_err(), "{wrong:?}");
    }
    assert_eq!(project::parse_version("1.2.3.4"), Ok([1, 2, 3, 4]),);
    assert_eq!(project::parse_version("7"), Ok([7, 0, 0, 0]));
    for wrong in ["", "1.", "1.2.3.4.5", "65536", "v1", "1.-2"] {
        assert!(project::parse_version(wrong).is_err(), "{wrong:?}");
    }
    let file = |line: &str| {
        format!("[game]\nname = \"G\"\n{line}\n[[places]]\nid = 1\nfile = \"G.rbxl\"\n")
    };
    assert!(
        error(&file("player-saves = \"a:b\"")).contains(":3: game.player-saves must be a folder")
    );
    assert!(error(&file("version = \"one\"")).contains(":3: game.version must be one to four"));
}

#[test]
fn an_icon_that_is_not_there_is_named() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("project-icon");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("G.rbxlx"), "<roblox version=\"4\"></roblox>").unwrap();
    let file = folder.join(project::FILE_NAME);
    std::fs::write(
        &file,
        "[game]\nname = \"G\"\nicon = \"gone.png\"\n\n[[places]]\nid = 1\nfile = \"G.rbxlx\"\n",
    )
    .unwrap();
    let why = project::read(&file).unwrap_err();
    assert_eq!(why.line, Some(3));
    assert!(
        why.message.contains("the icon `gone.png` is not there"),
        "{why}"
    );
}

#[test]
fn the_outputs_and_the_address_are_checked_by_the_same_rules_the_file_is() {
    let all = Outputs {
        standalone: false,
        standalone_windows: true,
        standalone_linux: true,
        standalone_android: false,
        client: false,
        client_windows: true,
        client_linux: true,
        client_android: false,
        server: true,
        server_windows: true,
        server_linux: true,
        browser: true,
        attach: false,
    };
    assert!(project::check_outputs(&all).is_ok());
    let browser_alone = Outputs {
        server: false,
        ..all
    };
    assert!(project::check_outputs(&browser_alone)
        .unwrap_err()
        .1
        .contains("browser = true needs server = true"));
    assert_eq!(
        project::check_outputs(&Outputs {
            attach: true,
            ..all
        })
        .unwrap_err()
        .0,
        Some("attach")
    );
    // The single-player game for no platform is not one.
    assert_eq!(
        project::check_outputs(&Outputs {
            standalone: true,
            standalone_windows: false,
            standalone_linux: false,
            ..all
        })
        .unwrap_err()
        .0,
        Some("standalone")
    );
    for (field, none) in [
        (
            "client",
            Outputs {
                client: true,
                client_windows: false,
                client_linux: false,
                ..all
            },
        ),
        (
            "server",
            Outputs {
                server_windows: false,
                server_linux: false,
                ..all
            },
        ),
    ] {
        assert_eq!(project::check_outputs(&none).unwrap_err().0, Some(field));
    }
    for good in [
        "https://play.example.com:50000",
        "http://127.0.0.1:50000",
        "https://[::1]:9",
    ] {
        assert!(project::check_coordinator(good).is_ok(), "{good}");
    }
    for bad in [
        "play.example.com",
        "https://",
        "https://:50000",
        "https://a b",
    ] {
        assert!(project::check_coordinator(bad).is_err(), "{bad}");
    }
}

#[test]
fn how_small_the_game_is_made_is_read_written_and_checked() {
    use placewright_packager::{Compress, Compression};

    let text = "[game]\nname = \"G\"\n\n[[places]]\nid = 1\nfile = \"G.rbxl\"\n\n[outputs]\n\
                compression = \"high\"   # for a small download\n";
    let mut project = parse(text).unwrap();
    assert_eq!(project.compression, Compress::all(Compression::High));
    assert!(project.notes.is_empty(), "{:?}", project.notes);
    assert_eq!(project.to_toml(), text);
    project.compression = Compress::all(Compression::None);
    let changed = project.to_toml();
    assert!(
        changed.contains("compression = \"none\"   # for a small download"),
        "{changed}"
    );
    let none = Compress::all(Compression::None);
    assert_eq!(parse(&changed).unwrap().compression, none);

    // A file that says nothing of it is built with minimal, and a new project says
    // nothing of it until it is another.
    let plain = text.replace("compression = \"high\"   # for a small download\n", "");
    assert_eq!(parse(&plain).unwrap().compression, Compress::default());
    let mut new = project::Project::new(PathBuf::from("n/placewright.toml"), "N".into());
    assert_eq!(new.compression, Compress::all(Compression::Minimal));
    assert!(!new.to_toml().contains("compression"));
    new.compression = Compress::all(Compression::Medium);
    assert!(new
        .to_toml()
        .contains("[outputs]\ncompression = \"medium\""));

    // Kinds at different levels have a line each, in place of the one for all; back at
    // one level, they have the one line again.
    project.compression.sound = Compression::High;
    let custom = project.to_toml();
    assert!(!custom.contains("\ncompression ="), "{custom}");
    for line in [
        "image-compression = \"none\"",
        "sound-compression = \"high\"",
        "mesh-compression = \"none\"",
    ] {
        assert!(custom.contains(line), "{custom}");
    }
    let read = parse(&custom).unwrap();
    assert_eq!(read.compression, project.compression);
    assert!(read.notes.is_empty(), "{:?}", read.notes);
    assert_eq!(read.to_toml(), custom);
    project = read;
    project.compression = Compress::all(Compression::High);
    let again = project.to_toml();
    assert!(again.contains("compression = \"high\"") && !again.contains("-compression"));

    // A kind's own line is over the line for all, in a file written by hand.
    let both = format!("{text}mesh-compression = \"none\"\n");
    let read = parse(&both).unwrap().compression;
    assert_eq!(
        (read.images, read.sound, read.meshes),
        (Compression::High, Compression::High, Compression::None)
    );

    let wrong = text.replace("\"high\"", "\"most\"");
    let said = ":9: outputs.compression must be \"none\", \"minimal\", \"medium\" or \"high\"";
    assert!(error(&wrong).contains(said), "{}", error(&wrong));
    let wrong = format!("{text}sound-compression = 3\n");
    assert!(
        error(&wrong).contains(":10: outputs.sound-compression"),
        "{}",
        error(&wrong)
    );
}

#[test]
fn locked_down_is_read_written_and_what_it_does_not_do_is_told() {
    let file = |outputs: &str| {
        format!(
            "[game]\nname = \"G\"\n\n[[places]]\nid = 1\nfile = \"G.rbxl\"\n\n[outputs]\n\
             coordinator = \"https://play.example.com:50000\"\n{outputs}\n"
        )
    };
    let mut project = parse(&file("client = true")).unwrap();
    assert!(!project.locked_down, "it is off until it is asked for");
    project.locked_down = true;
    assert!(project.to_toml().contains("locked-down = true"));
    let project = parse(&file("client = true\nlocked-down = true")).unwrap();
    assert!(project.locked_down && project.notes.is_empty());
    assert!(project.locked_down_limits().is_empty());
    assert!(error(&file("locked-down = \"yes\"")).contains("locked-down"));

    // What it cannot do is said, and does not stop the build.
    let limits = |outputs: &str| parse(&file(outputs)).unwrap().locked_down_limits();
    let browser = "client = true\nserver = true\nbrowser = true\n";
    assert!(limits(browser).is_empty());
    let told = limits(&format!("{browser}locked-down = true"));
    assert_eq!(told, [project::LOCKED_DOWN_NOT_BROWSERS]);
    let told = limits("server = true\nlocked-down = true");
    assert_eq!(told, [project::LOCKED_DOWN_NEEDS_CLIENT]);
    let hosts = "server = true\nhosting = \"agents\"\nlocked-down = true";
    assert!(limits(hosts).is_empty(), "the host machines check it");
    let mut plain = project;
    plain.coordinator = Some("http://127.0.0.1:50000".to_owned());
    assert_eq!(
        plain.locked_down_limits(),
        [project::LOCKED_DOWN_NEEDS_HTTPS]
    );
}

#[test]
fn how_the_server_is_hosted_is_read_written_and_checked() {
    use placewright_packager::Hosting;

    let text = "[game]\nname = \"G\"\n\n[[places]]\nid = 1\nfile = \"G.rbxl\"\n\n[outputs]\n\
                server = true\nhosting = \"agents\"   # a coordinator and hosts\n\
                coordinator = \"https://play.example.com:50000\"\n";
    let mut project = parse(text).unwrap();
    assert_eq!(project.hosting, Hosting::Agents);
    assert_eq!(project.coordinator_for_hosts, None);
    assert_eq!(project.hosts_join(), Some("https://play.example.com:50000"));
    assert!(project.notes.is_empty(), "{:?}", project.notes);
    assert_eq!(project.to_toml(), text);
    project.coordinator_for_hosts = Some("https://10.0.0.2:50000".into());
    let changed = project.to_toml();
    assert!(
        changed.contains("coordinator-for-hosts = \"https://10.0.0.2:50000\""),
        "{changed}"
    );
    assert_eq!(
        parse(&changed).unwrap().hosts_join(),
        Some("https://10.0.0.2:50000")
    );
    project.hosting = Hosting::Run;
    project.coordinator_for_hosts = None;
    let back = project.to_toml();
    assert!(
        back.contains("hosting = \"run\"   # a coordinator and hosts"),
        "{back}"
    );
    assert!(!back.contains("coordinator-for-hosts"), "{back}");

    // A new project says nothing of hosting until it is many machines.
    let mut new = project::Project::new(PathBuf::from("n/placewright.toml"), "N".into());
    assert!(!new.to_toml().contains("hosting"));
    new.hosting = Hosting::Agents;
    assert!(new.to_toml().contains("hosting = \"agents\""));

    let file = |line: &str| {
        format!("[game]\nname = \"G\"\n[[places]]\nid = 1\nfile = \"G.rbxl\"\n[outputs]\n{line}\n")
    };
    assert!(error(&file("hosting = \"two\""))
        .contains(":7: outputs.hosting must be \"run\", for `placewright-server run`"));
    assert!(error(&file("coordinator-for-hosts = \"10.0.0.2\""))
        .contains(":7: outputs.coordinator-for-hosts must be the address host machines join"));
}

#[test]
fn the_admin_panel_and_its_port_are_read_written_and_checked() {
    let file = |outputs: &str| {
        format!(
            "[game]\nname = \"G\"\n\n[[places]]\nid = 1\nfile = \"G.rbxl\"\n\n[outputs]\n\
             server = true\n{outputs}"
        )
    };
    // A file with neither field has the panel, and is written back as it was.
    let old = file("");
    let mut project = parse(&old).unwrap();
    assert!(project.admin_panel);
    assert_eq!((project.admin_port, project.admin_port()), (None, 50443));
    assert_eq!(project.to_toml(), old);
    project.admin_panel = false;
    project.admin_port = Some(8443);
    let changed = project.to_toml();
    assert!(changed.ends_with("admin-panel = false\nadmin-port = 8443\n"));
    let back = parse(&changed).unwrap();
    assert_eq!((back.admin_panel, back.admin_port), (false, Some(8443)));

    let given = file("admin-panel = true   # for us\nadmin-port = 9000   # let in\n");
    let mut project = parse(&given).unwrap();
    assert!(project.notes.is_empty(), "{:?}", project.notes);
    assert_eq!(project.to_toml(), given);
    project.admin_port = Some(9001);
    assert_eq!(project.to_toml(), given.replace("9000", "9001"));
    project.admin_port = None;
    assert!(!project.to_toml().contains("admin-port"));

    for wrong in ["0", "65536", "-1", "\"50443\"", "1.5"] {
        let why = error(&file(&format!("admin-port = {wrong}\n")));
        assert!(why.contains(":10: outputs.admin-port must be"), "{why}");
        assert!(why.contains("from 1 to 65535"), "{why}");
    }
    assert!(error(&file("admin-panel = 1\n")).contains("admin-panel"));

    // Not the port players join at, which an address may leave unsaid, or the file.
    for (address, port) in [
        ("coordinator = \"https://a.example.com:7000\"\n", 7000),
        ("coordinator = \"https://a.example.com\"\n", 443),
        ("", 50000),
    ] {
        let outputs = format!("{address}admin-port = {port}\n");
        let why = error(&file(&outputs));
        assert!(why.contains("is the port players join at"), "{why}");
        // With no panel, or no server, nothing else wants the port.
        parse(&file(&format!("{outputs}admin-panel = false\n"))).unwrap();
        parse(&file(&outputs).replace("server = true", "server = false")).unwrap();
    }
    // A file from before the panel whose players join at its port still reads.
    let taken = parse(&file("coordinator = \"https://a.example.com:50443\"\n")).unwrap();
    assert_eq!(taken.admin_port(), 50444);
}

/// What is made at Google takes days, so a project is kept before it has all of it; a build
/// still says what is missing.
#[test]
fn a_project_waits_for_what_google_gives() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("project-unfinished-android");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("Game.rbxlx"), "").unwrap();
    let path = folder.join("placewright.toml");
    let whole =
        "[game]\nname = \"Game\"\n\n[[places]]\nfile = \"Game.rbxlx\"\nid = 1\n\n[outputs]\n\
                 standalone-android = true\n\n[login]\ngoogle = true\ngoogle-client = \"1-a\"\n\
                 google-web-client = \"1-b\"\n\n[android]\nstandalone-app-id = \"a.b\"\n";
    let unfinished = |text: &str| {
        let providers = placewright_payments::providers();
        project::parse_unfinished_among(&path, text, providers)
    };
    project::parse(&path, whole).unwrap();
    for (line, is_needed) in [
        ("google-client = \"1-a\"\n", true),
        ("google-web-client = \"1-b\"\n", false),
        ("standalone-app-id = \"a.b\"\n", true),
    ] {
        let text = whole.replace(line, "");
        assert_ne!(text, whole);
        unfinished(&text).unwrap();
        assert_eq!(project::parse(&path, &text).is_err(), is_needed, "{line}");
    }
    // What is wrong is so either way.
    assert!(unfinished(&whole.replace("\"a.b\"", "\"ab\"")).is_err());
}
