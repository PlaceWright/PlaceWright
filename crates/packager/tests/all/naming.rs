//! An asset file renamed with all that names it, and paths turned in a tree.

use crate::common;

use std::path::Path;

use placewright_native::asset_lock::{self, Lock, Sent, To, Uploaded};
use placewright_packager::assets;
use placewright_packager::naming::{self, Form, Turn};
use placewright_packager::{project, Project};

/// A game of one place, in a folder as Rojo reads it.
fn game(name: &str) -> Project {
    let folder = common::folder("naming", name);
    let write = |path: &str, text: &str| {
        let path = folder.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "placewright.toml",
        "[game]\nname = \"Test\"\nicon = \"assets/images/door.png\" # ours\n\
         [[places]]\nid = 1\nfile = \"default.project.json\"\n",
    );
    write(
        "default.project.json",
        r#"{"name": "Test", "tree": {"$className": "DataModel",
  "Workspace": {"Door": {"$className": "Decal", "$properties": {
    "Texture": "asset://images/door.png"}}},
  "ReplicatedStorage": {"Code": {"$path": "src"}}}}"#,
    );
    write(
        "src/Main.luau",
        "local door = 'asset://images/door.png' -- asset://images/door.png\n\
         local other = \"asset://images/doors.png\"\n\
         local made = \"asset://images/\" .. name\n",
    );
    write(
        "src/Shown.model.json",
        r#"{"ClassName": "ImageLabel", "Properties": {
  // The door.
  "Image": "asset://images/door.png"}}"#,
    );
    write("src/Name.txt", "asset://images/door.png");
    write("src/list.json", r#"["asset://images/door.png"]"#);
    let png = placewright_pack::image::encode_png(1, 1, &[9; 4]).unwrap();
    for image in ["door", "doors"] {
        let path = folder.join(format!("assets/images/{image}.png"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, &png).unwrap();
    }
    write("assets/film.webm", "a");
    write("assets/film.mp4", "b");
    write("assets/7.png", "c");
    project::read(&folder.join("placewright.toml")).unwrap()
}

fn read(project: &Project, path: &str) -> String {
    std::fs::read_to_string(project.folder().join(path)).unwrap()
}

#[test]
fn a_file_is_renamed_with_all_that_names_it() {
    let game = game("all");
    let lock_file = asset_lock::beside(&game.path);
    let lock = Lock {
        uploaded: vec![Uploaded {
            sent: Sent {
                file: "images/door.png".to_owned(),
                to: To::User(5),
                from: None,
                kind: "Image".to_owned(),
                sha256: "1".repeat(64),
            },
            id: 77,
            model: None,
            was: vec![],
            reviewing: false,
        }],
        attempts: vec![],
    };
    lock.write(&lock_file).unwrap();

    let plan = naming::rename(&game, "images/door.png", "new/It's a door.png").unwrap();
    // Nothing is written before it is asked for.
    assert!(read(&game, "src/Name.txt").ends_with("images/door.png"));
    let left: Vec<String> = plan.edits.left.iter().map(ToString::to_string).collect();
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].starts_with("src/Main.luau:3: asset://images/: "));
    plan.apply().unwrap();

    let to = "asset://new/It's a door.png";
    assert_eq!(
        read(&game, "src/Main.luau"),
        "local door = 'asset://new/It\\'s a door.png' -- asset://images/door.png\n\
         local other = \"asset://images/doors.png\"\n\
         local made = \"asset://images/\" .. name\n"
    );
    for file in [
        "default.project.json",
        "src/Shown.model.json",
        "src/list.json",
    ] {
        assert!(read(&game, file).contains(&format!("\"{to}\"")), "{file}");
    }
    assert!(read(&game, "src/Shown.model.json").contains("// The door."));
    assert_eq!(read(&game, "src/Name.txt"), to);
    assert!(
        read(&game, "placewright.toml").contains("icon = \"assets/new/It's a door.png\" # ours\n")
    );
    let folder = game.assets_folder();
    assert!(folder.join("new/It's a door.png").is_file());
    assert!(!folder.join("images/door.png").exists());
    let lock = Lock::read(&lock_file).unwrap();
    assert_eq!(lock.of("new/It's a door.png", To::User(5)).unwrap().id, 77);
}

#[test]
fn a_rename_that_would_lose_something_is_refused_whole() {
    let game = game("refused");
    let why = |from: &str, to: &str| naming::rename(&game, from, to).unwrap_err();
    assert!(why("images/gone.png", "a.png").contains("no file"));
    assert!(why("images/Door.png", "a.png").contains("but `images/door.png`"));
    assert!(why("images/door.png", "../a.png").contains("no `.` or `..`"));
    assert!(why("images/door.png", "images/DOORS.png").contains("already"));
    assert!(why("images/door.png", "images/door.png").contains("already"));
    assert!(why("images/door.png", "rbxasset/a.png").contains("other references"));
    assert!(why("7.png", "a.png").contains("id"));
    assert!(why("images/door.png", "12.png").contains("id"));

    // What is for Roblox goes with what the game plays.
    let plan = naming::rename(&game, "film.webm", "films/Film.webm").unwrap();
    plan.apply().unwrap();
    let folder = game.assets_folder();
    assert!(folder.join("films/Film.mp4").is_file() && folder.join("films/Film.webm").is_file());

    // A file changed since it was looked at stops it before anything is written.
    let plan = naming::rename(&game, "images/door.png", "a.png").unwrap();
    std::fs::write(game.folder().join("src/Name.txt"), "mine").unwrap();
    assert!(plan.apply().unwrap_err().contains("meanwhile"));
    assert!(folder.join("images/door.png").is_file());
    assert!(read(&game, "default.project.json").contains("images/door.png"));

    // One that a file not ours to write names would be missing there.
    let item = "<roblox version=\"4\"><Item class=\"Decal\" referent=\"A\"><Properties>\
        <Content name=\"Texture\"><url>asset://images/door.png</url></Content>\
        </Properties></Item></roblox>";
    std::fs::write(game.folder().join("src/Old.rbxmx"), item).unwrap();
    let why = why("images/door.png", "a.png");
    assert!(
        why.contains("src/Old.rbxmx: Decal: ") && why.contains("XML"),
        "{why}"
    );
    assert!(folder.join("images/door.png").is_file());
}

/// A binary model of the game is changed and is still one.
#[test]
fn a_model_file_is_changed_too() {
    let game = game("model");
    let xml = "<roblox version=\"4\"><Item class=\"Script\" referent=\"A\"><Properties>\
        <string name=\"Name\">S</string>\
        <ProtectedString name=\"Source\">x = \"asset://images/door.png\"</ProtectedString>\
        </Properties></Item></roblox>";
    let dom = placewright_place::read_dom(xml.as_bytes()).unwrap();
    let top = dom.root().children().to_vec();
    let bytes = placewright_place::write_dom(&dom, &top, placewright_place::Format::Binary);
    let model = game.folder().join("src/S.rbxm");
    std::fs::write(&model, bytes.unwrap()).unwrap();
    naming::rename(&game, "images/door.png", "a.png")
        .unwrap()
        .apply()
        .unwrap();
    let dom = placewright_place::read_dom(&std::fs::read(&model).unwrap()).unwrap();
    let script = dom.get_by_ref(dom.root().children()[0]).unwrap();
    assert!(format!("{:?}", script.properties).contains("asset://a.png"));
}

#[test]
fn the_paths_of_a_tree_are_turned_for_a_copy_of_it() {
    let game = game("tree");
    let file = game.place_path(&game.places[0]);
    let classes = placewright_classdata::class_db();
    let mut place = placewright_project::alone(Path::new(&file))
        .read(&classes)
        .unwrap();
    let (turned, left) = naming::in_tree(&mut place, &|reference, form| match form {
        _ if reference == "asset://images/door.png" => Turn::To("rbxassetid://9".to_owned()),
        Form::Whole => Turn::Stays("it was not uploaded".to_owned()),
        _ => Turn::To(String::new()),
    });
    // The property, the script, the model, the text and the list.
    assert_eq!(turned, 5);
    let left: Vec<String> = left.iter().map(ToString::to_string).collect();
    assert_eq!(
        left,
        [
            "ReplicatedStorage.Code.Main:2: asset://images/doors.png: it was not uploaded",
            "ReplicatedStorage.Code.Main:3: asset://images/: a script puts it together as it runs"
        ]
    );
    let out = game.folder().join("Out.rbxlx");
    place.write_place(&classes, &out).unwrap();
    let text = std::fs::read_to_string(out).unwrap();
    assert_eq!(text.matches("rbxassetid://9").count(), 5);
    // The one left is that of the comment.
    assert_eq!(text.matches("asset://images/door.png").count(), 1);
}

/// What a game of [`game`] is with its door renamed, by the texts of its files.
fn door_is(game: &Project, path: &str) {
    let to = format!("asset://{path}");
    for file in [
        "default.project.json",
        "src/Shown.model.json",
        "src/Main.luau",
    ] {
        assert!(read(game, file).contains(&to), "{file}");
    }
    assert_eq!(read(game, "src/Name.txt"), to);
    assert!(game.assets_folder().join(path).is_file());
    assert_eq!(naming::unfinished(game), None);
}

#[test]
fn a_rename_cut_short_at_any_moment_is_finished() {
    let (from, to) = ("images/door.png", "doors/front.png");
    for moment in 0..4 {
        let game = game(&format!("cut-{moment}"));
        let plan = naming::rename(&game, from, to).unwrap();
        let note = game.folder().join(".placewright/renaming");
        std::fs::create_dir_all(note.parent().unwrap()).unwrap();
        std::fs::write(&note, format!(r#"[["{from}","{to}"]]"#)).unwrap();
        if moment == 1 {
            // Some of the files, as they would be.
            let path = game.folder().join("src/Name.txt");
            std::fs::write(path, format!("asset://{to}")).unwrap();
        }
        if moment >= 2 {
            plan.edits.write().unwrap();
        }
        if moment == 3 {
            let (old, new) = &plan.moves[0];
            std::fs::create_dir_all(new.parent().unwrap()).unwrap();
            std::fs::rename(old, new).unwrap();
        }
        let unfinished = naming::unfinished(&game).unwrap();
        unfinished.finish(&game).unwrap();
        door_is(&game, to);
        assert!(!note.exists());
    }
}

#[test]
fn a_rename_that_fails_leaves_all_as_it_was_and_writes_over_nothing() {
    let game = game("fails");
    let plan = naming::rename(&game, "images/door.png", "doors/front.png").unwrap();
    let taken = game.assets_folder().join("doors/front.png");
    std::fs::create_dir_all(taken.parent().unwrap()).unwrap();
    std::fs::write(&taken, "somebody's").unwrap();
    let why = plan.apply().unwrap_err();
    assert!(
        why.contains("there is a file") && why.contains("Nothing was changed"),
        "{why}"
    );
    door_is(&game, "images/door.png");
    assert_eq!(std::fs::read(&taken).unwrap(), b"somebody's");
}

#[test]
fn a_file_is_added_under_a_name_of_its_own() {
    let folder = common::folder("naming", "added");
    let assets_folder = folder.join("assets");
    let put = |name: &str, bytes: &[u8]| {
        let path = folder.join("from").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        path
    };
    let png = |shade| placewright_pack::image::encode_png(1, 1, &[shade; 4]).unwrap();
    let add = |file: &Path| assets::add(&assets_folder, file);
    let door = put("Door.png", &png(1));
    assert_eq!(add(&door).unwrap(), "images/Door.png");
    assert_eq!(add(&door).unwrap(), "images/Door.png", "it is there");
    // Another that Windows would take for the same.
    let other = put("other/door.png", &png(2));
    assert_eq!(add(&other).unwrap(), "images/door 2.png");
    assert_eq!(
        std::fs::read(assets_folder.join("images/Door.png")).unwrap(),
        png(1)
    );
    assert_eq!(
        add(&put("nul.png", &png(3))).unwrap(),
        "images/asset nul.png"
    );
    // A number is no asset's id there.
    assert_eq!(add(&put("12.png", &png(4))).unwrap(), "images/12.png");
    let inside = assets_folder.join("images/Door.png");
    assert_eq!(add(&inside).unwrap(), "images/Door.png");
    assert!(add(&put("notes.txt", b"hello"))
        .unwrap_err()
        .contains("no asset can be"));
}
