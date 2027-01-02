//! Changes are written to the project's files: any mix of them is there when the project is
//! opened again, and all of them taken back leave every file as it was.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use placewright_core::{DataModel, InstanceId, Value};
use placewright_editor::commands::may_leave;
use placewright_editor::document::{self, Document};
use placewright_editor::output::Level;
use placewright_editor::{Editor, State};
use placewright_place::read_dom;
use placewright_project::{Folder, Options};
use placewright_testkit::{places, text};

use crate::making::Outside;

/// The mixes that are tried: so many, or those of `PLACEWRIGHT_SEEDS`, as `100..400`, for
/// whoever wants to try more.
fn seeds(many: u64) -> std::ops::Range<u64> {
    let named = std::env::var("PLACEWRIGHT_SEEDS").ok();
    let named = named.as_deref().and_then(|of| of.split_once(".."));
    let named = named.and_then(|(from, to)| Some(from.parse().ok()?..to.parse().ok()?));
    named.unwrap_or(0..many)
}

/// Numbers that are the same each time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % sides as u64) as usize
    }

    fn one<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.roll(of.len())]
    }
}

/// Every file and folder in a folder, and what is in each file.
pub fn contents(folder: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        // What the editor keeps for itself.
        if path.ends_with(".placewright") {
            continue;
        }
        if path.is_dir() {
            found.extend(contents(&path));
            found.insert(path, None);
        } else {
            let bytes = fs::read(&path).unwrap();
            found.insert(path, Some(bytes));
        }
    }
    found
}

/// What differs between two folders, by the names.
pub fn differences(
    was: &BTreeMap<PathBuf, Option<Vec<u8>>>,
    is: &BTreeMap<PathBuf, Option<Vec<u8>>>,
) -> Vec<String> {
    let all: std::collections::BTreeSet<&PathBuf> = was.keys().chain(is.keys()).collect();
    let all = all
        .into_iter()
        .filter(|path| was.get(*path) != is.get(*path));
    all.map(|path| {
        let text = |of: &BTreeMap<PathBuf, Option<Vec<u8>>>| match of.get(path) {
            None => "nothing".to_owned(),
            Some(None) => "a folder".to_owned(),
            Some(Some(bytes)) => String::from_utf8_lossy(bytes).chars().take(1500).collect(),
        };
        format!(
            "{}\n--- was\n{}\n--- is\n{}",
            path.display(),
            text(was),
            text(is)
        )
    })
    .collect()
}

fn model(state: &State) -> &DataModel {
    state.document.as_ref().unwrap().model()
}

/// An instance and all that is in it as text, whatever order things are in.
fn described(model: &DataModel, id: InstanceId, lines: &mut Vec<String>) {
    let class = model.class_name(id).unwrap();
    let indent = format!("{}: ", model.full_name(id).unwrap());
    lines.push(format!("{indent}[{class}] {}", model.name(id).unwrap()));
    let mut all: Vec<String> = Vec::new();
    for (name, value) in model.properties(id).unwrap() {
        let is_default = model.class_db().default(&class, name) == Some(value);
        let is_nothing = match value {
            Value::Instance(Some(to)) => !model.is_descendant_of(*to, model.root()).unwrap(),
            value => matches!(value, Value::Nil | Value::Instance(None)),
        };
        if name == "Attributes" {
            for (name, value) in placewright_classdata::attributes(model, id) {
                if !name.starts_with("Rojo_") {
                    let value = text::describe(model, &value);
                    all.push(format!("{indent}  @{name} = {value}"));
                }
            }
        } else if name == "Tags" {
            let tags = model.tags(id).unwrap();
            if tags.iter().count() > 0 {
                all.push(format!("{indent}  {tags:?}"));
            }
        } else if !is_default && !is_nothing && !["UniqueId", "HistoryId"].contains(&name) {
            all.push(format!(
                "{indent}  {name} = {}",
                text::describe(model, value)
            ));
        }
    }
    all.sort();
    lines.append(&mut all);
    let children = model.children(id).unwrap();
    let mut children: Vec<Vec<String>> = children
        .into_iter()
        .map(|child| {
            let mut lines = Vec::new();
            described(model, child, &mut lines);
            lines
        })
        .collect();
    children.sort();
    lines.extend(children.concat());
}

/// The lines that only one of two has.
fn unlike(ours: &[String], theirs: &[String]) -> Vec<String> {
    let without = |some: &[String], others: &[String], mark: &str| {
        let mut left: HashMap<&str, usize> = HashMap::new();
        for line in others {
            *left.entry(line.as_str()).or_default() += 1;
        }
        let mut only = Vec::new();
        for line in some {
            match left.get_mut(line.as_str()).filter(|count| **count > 0) {
                Some(count) => *count -= 1,
                None => only.push(format!("{mark} {line}")),
            }
        }
        only
    };
    let mut all = without(ours, theirs, "-");
    all.extend(without(theirs, ours, "+"));
    if all.is_empty() && ours != theirs {
        all = text::differences(ours, theirs);
    }
    all.truncate(20);
    all
}

fn all_of(model: &DataModel) -> Vec<String> {
    let mut lines = Vec::new();
    described(model, model.root(), &mut lines);
    lines
}

fn open(game: &Path, place: &Path) -> Document {
    let (document, _) = document::open(place, Some(game)).unwrap();
    document
}

/// An editor with a place of a project open in it.
fn editor(game: &Path, place: &Path, auto: bool) -> Editor {
    let mut editor = Editor::new(None);
    editor.state.preferences.auto_save = auto;
    editor.state.show(open(game, place));
    editor
}

fn troubles(editor: &Editor) -> Vec<String> {
    let lines = editor.state.output.lines().iter();
    let lines = lines.filter(|line| line.level != Level::Plain);
    lines.map(|line| line.words.clone()).collect()
}

const NAMES: &[&str] = &[
    "Part",
    "part",
    "Lamp",
    "a/b",
    "init",
    "Main.server",
    "Tree",
    "Con",
    "",
    "$x",
    "Coin",
];

const CLASSES: &[&str] = &[
    "Part",
    "Part",
    "Folder",
    "Folder",
    "Model",
    "Script",
    "ModuleScript",
    "LocalScript",
    "StringValue",
    "ObjectValue",
    "Attachment",
    "PointLight",
    "Frame",
    "Configuration",
];

/// Does something to the place that a person could.
fn change(state: &mut State, dice: &mut Dice) {
    let model = model(state);
    let all: Vec<InstanceId> = model.descendants(model.root()).unwrap();
    let id = dice.one(&all);
    let other = dice.one(&all);
    let parent = dice.one(&all);
    let is_a = |class: &str| model.is_a(id, class) == Ok(true);
    let (leaves, is_part) = (may_leave(model, id), is_a("BasePart"));
    let is_script = is_a("LuaSourceContainer");
    let (is_model, is_link) = (is_a("Model"), is_a("ObjectValue"));
    let number = dice.roll(1000) as f32 / 8.0;
    let words: Value = (*dice.one(&["one", "two\nlines", "\"three\" \\ é", ""])).into();
    let (name, class) = (dice.one(NAMES), dice.one(CLASSES));
    match dice.roll(16) {
        0 | 1 if leaves => drop(state.edit("Name", |edit| edit.set(id, "Name", name.into()))),
        2 | 3 if is_part => {
            let (name, value) = match dice.roll(5) {
                0 => ("Position", Value::Vector3([number, 1.5, -number])),
                1 => (
                    "Color",
                    Value::Color3([(number as u8) as f32 / 255.0, 1.0, 0.0]),
                ),
                2 => ("Size", Value::Vector3([number + 0.5, 2.0, 1.0])),
                3 => ("Anchored", Value::Bool(number > 60.0)),
                _ => ("Orientation", Value::Vector3([0.0, number, 15.0])),
            };
            state.edit("Set", |edit| edit.set(id, name, value));
        }
        4 if is_script => drop(state.edit("Source", |edit| edit.set(id, "Source", words))),
        2..=4 => drop(state.edit("Attribute", |edit| {
            edit.set_attribute(id, dice.one(&["A", "B"]), Some(&words))
        })),
        5 => drop(state.edit("Tag", |edit| edit.add_tag(id, dice.one(&["t", "u"])))),
        6..=8 => drop(state.edit("Insert", |edit| {
            let new = edit.create(class)?;
            edit.set(new, "Name", name.into())?;
            edit.set_parent(new, parent)
        })),
        9 if leaves => drop(state.edit("Copy", |edit| {
            let Some(copy) = edit.copy(id)? else {
                return Ok(());
            };
            edit.set_parent(copy, parent)
        })),
        10 if leaves => drop(state.edit("Delete", |edit| edit.remove(id))),
        11 | 12 if leaves => drop(state.edit("Move", |edit| edit.set_parent(id, parent))),
        13 if is_model => {
            state.edit("Primary", |edit| edit.set(id, "PrimaryPart", other.into()));
        }
        13 | 14 if is_link => {
            state.edit("Link", |edit| edit.set(id, "Value", other.into()));
        }
        15 => match dice.roll(2) {
            0 => state.undo(),
            _ => state.redo(),
        },
        _ => {}
    }
}

/// A mix of changes, saved now and then, looked at from the files and taken back.
fn mix(game: &Path, place: &Path, seed: u64, auto: bool, all_saved: bool) {
    let root = game.parent().unwrap();
    let before = contents(root);
    let mut editor = editor(game, place, auto);
    let mut dice = Dice(seed);
    let at_first = all_of(model(&editor.state));
    let mut now = 10.0;
    for round in 0..4 {
        for _ in 0..8 {
            change(&mut editor.state, &mut dice);
            now += dice.one(&[0.01, 0.1, 1.0]);
            editor.tick(now);
        }
        // Those that were refused, as a part as its own parent is.
        editor.state.output.clear();
        if auto {
            editor.tick(now + 1.0);
            now += 2.0;
            editor.tick(now);
        } else {
            editor.state.save();
        }
        let document = editor.state.document.as_ref().unwrap();
        let problems = !document.refused().is_empty();
        let troubles = troubles(&editor);
        // Saved is what is all in the files, and nothing else is.
        assert_eq!(
            document.is_saved(),
            !problems,
            "seed {seed}, round {round}: {troubles:#?}"
        );
        let changed = document
            .refused()
            .iter()
            .any(|why| why.contains("something else changed"));
        assert!(!changed, "seed {seed}, round {round}: {troubles:#?}");
        if all_saved {
            assert!(!problems, "seed {seed}, round {round}: {troubles:#?}");
        }
        if !problems && all_saved {
            let (again, warnings) = document::open(place, Some(game)).unwrap();
            let (ours, theirs) = (all_of(model(&editor.state)), all_of(again.model()));
            let wrong = unlike(&ours, &theirs);
            let files = || differences(&before, &contents(root)).join("\n");
            assert!(
                wrong.is_empty(),
                "seed {seed}, round {round}: {}\n{warnings:#?}\n{}",
                wrong.join("\n"),
                files().chars().take(40_000).collect::<String>()
            );
        }
    }
    while editor
        .state
        .document
        .as_ref()
        .unwrap()
        .history()
        .undo_name()
        .is_some()
    {
        editor.state.undo();
    }
    assert_eq!(all_of(model(&editor.state)), at_first);
    now += 1.0;
    editor.tick(now);
    editor.tick(now + 2.0);
    if !auto {
        editor.state.save();
    }
    let wrong = differences(&before, &contents(root));
    assert!(
        wrong.is_empty(),
        "seed {seed}, auto {auto}: {}\n{:#?}",
        wrong.join("\n"),
        troubles(&editor)
    );
}

const GAME: &str = "[game]\nname = \"Mix\"\n\n[[places]]\nname = \"Main\"\nfile = \"place\"\n";

/// A project with a place of `fixtures/places`.
pub fn of_place(name: &str) -> (Outside, PathBuf, PathBuf) {
    let outside = Outside::new();
    let game = outside.write("placewright.toml", GAME);
    let place = outside.0.join("place");
    let options = Options {
        name: "Mix".to_owned(),
        ..Options::default()
    };
    let dom = read_dom(&places::bytes(name)).unwrap();
    let folder = Folder::of_place(dom, &placewright_classdata::class_db(), &options);
    folder.write(&place, false).unwrap();
    (outside, game, place)
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        match entry.file_type().unwrap().is_dir() {
            true => copy(&entry.path(), &to),
            false => drop(fs::copy(entry.path(), to).unwrap()),
        }
    }
}

/// The projects of `fixtures/projects`, and where in each the place is.
const EVERY_KIND: &[(&str, &str)] = &[
    ("files", ""),
    ("nested", "places/main"),
    ("references", ""),
    ("rules", ""),
    ("terrain", ""),
    ("values", ""),
];

fn of_project(name: &str, within: &str) -> (Outside, PathBuf, PathBuf) {
    let all = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/projects");
    let outside = Outside::new();
    copy(&all.join(name), &outside.0.join("place"));
    let place = match within {
        "" => "place".to_owned(),
        within => format!("place/{within}"),
    };
    let text = GAME.replace("\"place\"", &format!("{place:?}"));
    let game = outside.write("placewright.toml", &text);
    let place = outside.0.join(place);
    (outside, game, place)
}

const WRITTEN: &[&str] = &[
    "17-interaction/Interaction.rbxlx",
    "16-services/Services.rbxlx",
    "20-ik/IK.rbxlx",
];

fn mixes(auto: bool) {
    for (n, name) in WRITTEN.iter().enumerate() {
        for seed in seeds(12) {
            let (_outside, game, place) = of_place(name);
            mix(&game, &place, seed * 10 + n as u64, auto, true);
        }
    }
}

#[test]
fn any_mix_of_changes_is_saved_by_itself_and_taken_back() {
    mixes(true);
}

#[test]
fn any_mix_of_changes_is_saved_when_asked_and_taken_back() {
    mixes(false);
}

/// Whether something is kept of the places of a project for the next opening.
pub fn is_kept(root: &Path) -> bool {
    let kept = fs::read_dir(root.join(".placewright/recovery"));
    kept.is_ok_and(|mut kept| kept.next().is_some())
}

/// Opens a project as a person does, and wants back what was not saved.
fn open_again(root: &Path) -> Editor {
    let mut next = Editor::new(None);
    next.state.open(root);
    let finish = |editor: &mut Editor| {
        for tick in 0..4 {
            // The window says what it is opening before it does.
            egui::__run_test_ui(|ui| editor.ui(ui));
            editor.tick(f64::from(tick) / 100.0);
        }
    };
    finish(&mut next);
    if let Some(question) = next.state.question.take() {
        (question.answers[0].1)(&mut next.state);
        finish(&mut next);
    }
    assert!(next.state.question.is_none(), "asked again");
    next
}

/// Does some changes, ends the editor a moment later without a word, and has another put back
/// what was not saved.
fn end(game: &Path, place: &Path, seed: u64, what: &str) {
    let root = game.parent().unwrap();
    let mut ended = editor(game, place, seed.is_multiple_of(2));
    let mut dice = Dice(seed);
    let mut now = 10.0;
    for _ in 0..20 {
        change(&mut ended.state, &mut dice);
        now += dice.one(&[0.01, 0.3, 1.2]);
        ended.tick(now);
    }
    ended.tick(now + 0.3);
    let ours = all_of(model(&ended.state));
    drop(ended);
    let mut next = open_again(root);
    assert!(
        next.state.document.is_some(),
        "seed {seed}, {what}: {:#?}",
        troubles(&next)
    );
    let mut wrong = unlike(&ours, &all_of(model(&next.state)));
    // A property that no class has is not changed here, and may be in one of two alike.
    wrong.retain(|line| !line.contains("NotAProperty"));
    assert!(wrong.is_empty(), "seed {seed}, {what}: {wrong:#?}");
    assert!(
        troubles(&next)
            .iter()
            .all(|line| !line.starts_with("not put back")),
        "seed {seed}, {what}: {:#?}",
        troubles(&next)
    );
    // What the files could not take is kept for the next time again.
    next.tick(5.0);
    next.tick(5.3);
    let is_saved = next.state.document.as_ref().unwrap().is_saved();
    assert_eq!(is_kept(root), !is_saved, "seed {seed}, {what}");
}

#[test]
fn an_editor_that_is_ended_loses_no_change() {
    for (n, name) in WRITTEN.iter().enumerate() {
        for seed in seeds(12) {
            let (_outside, game, place) = of_place(name);
            end(&game, &place, seed * 10 + 7000 + n as u64, name);
        }
    }
}

/// The same with files that cannot take every change.
#[test]
fn an_editor_that_is_ended_loses_no_change_that_was_refused() {
    for (name, within) in EVERY_KIND {
        for seed in seeds(20) {
            let (_outside, game, place) = of_project(name, within);
            end(&game, &place, seed, name);
        }
    }
}

/// A name that differs in case alone is the same file to Windows, and another to a reader.
#[test]
fn a_folder_is_renamed_by_the_case_of_its_letters() {
    for auto in [false, true] {
        let outside = Outside::new();
        let tree =
            r#"{"name": "P", "tree": {"$className": "DataModel", "Workspace": {"$path": "w"}}}"#;
        outside.write("place/default.project.json", tree);
        outside.write("place/w/Tree/Inner/Leaf.luau", "return 1");
        outside.write(
            "place/w/Tree/init.meta.json",
            "{\"attributes\": {\"A\": 1}}\n",
        );
        let game = outside.write("placewright.toml", GAME);
        let place = outside.0.join("place");
        let before = contents(&outside.0);
        let mut editor = editor(&game, &place, auto);
        let all = model(&editor.state)
            .descendants(model(&editor.state).root())
            .unwrap();
        let named = |name: &str| {
            let model = model(&editor.state);
            let found = all.iter().find(|id| &*model.name(**id).unwrap() == name);
            *found.unwrap()
        };
        let (tree, leaf) = (named("Tree"), named("Leaf"));
        let save = |editor: &mut Editor, now: f64| match auto {
            true => {
                editor.tick(now);
                editor.tick(now + 2.0);
            }
            false => drop(editor.state.save()),
        };
        let rename = |editor: &mut Editor, id, name: &str| {
            editor
                .state
                .edit("Name", |edit| edit.set(id, "Name", name.into()));
        };
        rename(&mut editor, tree, "tree");
        save(&mut editor, 10.0);
        let folder = outside.0.join("place/w");
        let files = contents(&folder);
        assert!(
            files.contains_key(&folder.join("tree/init.meta.json")),
            "{files:#?}"
        );
        assert!(
            files.contains_key(&folder.join("tree/Inner/Leaf.luau")),
            "{files:#?}"
        );
        rename(&mut editor, leaf, "leaf");
        rename(&mut editor, tree, "TREE");
        save(&mut editor, 20.0);
        let again = open(&game, &place);
        assert_eq!(all_of(model(&editor.state)), all_of(again.model()));
        for _ in 0..3 {
            editor.state.undo();
        }
        save(&mut editor, 30.0);
        let wrong = differences(&before, &contents(&outside.0));
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}

/// Projects that other tools wrote, with every kind of file there is. What of them is not
/// changed is said, and all the rest is as it was once it is taken back.
#[test]
fn changes_to_projects_of_every_kind_are_taken_back() {
    for (name, within) in EVERY_KIND {
        for seed in seeds(20) {
            let (_outside, game, place) = of_project(name, within);
            mix(&game, &place, seed, seed % 2 == 0, false);
        }
    }
}
