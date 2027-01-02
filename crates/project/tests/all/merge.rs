//! Three versions of a file joined into one.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use placewright_classdata::class_db;
use placewright_core::ClassDb;
use placewright_place::{read_dom, write_dom, Format};
use placewright_project::merge::{merge, Merge, Side, Stated, What};
use placewright_project::Place;
use placewright_terrain::{Grid, Material, SlotLook, Slots, Voxel, NEW_PLACE_COLORS};
use rbx_dom_weak::{InstanceBuilder, WeakDom};
use rbx_types::{Attributes, BinaryString, Ref, SharedString, Tags, UniqueId, Variant, Vector3};

const SIDES: [Side; 3] = [Side::Common, Side::Ours, Side::Theirs];

fn join_as(name: &str, versions: [&[u8]; 3], classes: &ClassDb) -> Merge {
    merge(Path::new(name), versions, classes).unwrap_or_else(|why| panic!("{why}"))
}

fn join(name: &str, [common, ours, theirs]: [&str; 3]) -> Merge {
    let versions = [common, ours, theirs].map(str::as_bytes);
    join_as(name, versions, &class_db())
}

fn text(merge: &Merge) -> String {
    let file = merge.file().unwrap_or_else(|why| panic!("{why}"));
    let file = file.unwrap_or_else(|| panic!("{:#?}", merge.questions()));
    String::from_utf8(file).unwrap()
}

fn asked(merge: &Merge) -> Vec<String> {
    merge.questions().iter().map(ToString::to_string).collect()
}

const BRIDGE: &str = r#"{
  "className": "Model",
  "children": [
    {
      "name": "Deck",
      "className": "Part",
      "properties": {
        "Anchored": true,
        "Size": [4, 1, 20]
      }
    },
    {
      "name": "Rail",
      "className": "Part",
      "properties": {
        "Anchored": true,
        "Size": [1, 2, 20]
      }
    },
    {
      "name": "Lamp",
      "className": "Part",
      "properties": {
        "Material": "Neon",
        "Size": [1, 1, 1]
      },
      "children": [
        {
          "name": "Light",
          "className": "PointLight",
          "properties": {
            "Brightness": 2
          }
        }
      ]
    }
  ]
}
"#;

/// The text with one piece of it replaced, which must be there.
fn with(text: &str, old: &str, new: &str) -> String {
    assert!(text.contains(old), "no {old}");
    text.replacen(old, new, 1)
}

/// An item of the list of children that `name` begins, with the comma after it.
fn item(text: &str, name: &str) -> String {
    let start = text
        .find(&format!("    {{\n      \"name\": \"{name}\""))
        .unwrap();
    let end = start + text[start..].find("\n    }").unwrap() + "\n    }".len();
    let comma = usize::from(text[end..].starts_with(','));
    text[start..end + comma].to_owned()
}

#[test]
fn what_each_side_changed_is_joined() {
    let ours = with(BRIDGE, "[4, 1, 20]", "[6, 1, 20]");
    let theirs = with(BRIDGE, "\"Anchored\": true", "\"CanCollide\": false");
    let theirs = with(
        &theirs,
        "\"Brightness\": 2",
        "\"Brightness\": 3,\n            \"Range\": 12",
    );
    let merge = join("Bridge.model.json", [BRIDGE, &ours, &theirs]);
    assert_eq!(asked(&merge), [""; 0]);
    // Only the lines theirs changed are other than ours.
    assert_eq!(text(&merge), with(&theirs, "[4, 1, 20]", "[6, 1, 20]"));
}

#[test]
fn what_both_changed_is_asked_about() {
    let ours = with(BRIDGE, "[4, 1, 20]", "[6, 1, 20]");
    let theirs = with(BRIDGE, "[4, 1, 20]", "[4, 1, 30]");
    let mut merge = join("Bridge.model.json", [BRIDGE, &ours, &theirs]);
    assert_eq!(
        asked(&merge),
        [
            "Bridge.Deck (Part): Size is [6, 1, 20] in ours and [4, 1, 30] in theirs, and was \
          [4, 1, 20]"
        ]
    );
    let question = &merge.questions()[0];
    assert_eq!(question.what, What::Property("Size".to_owned()));
    let size = Variant::Vector3(Vector3::new(6.0, 1.0, 20.0));
    assert_eq!(question.values[1], Stated::Value(size));
    let steps = vec!["children".into(), placewright_project::Step::Item(0)];
    assert_eq!(question.at[2], Some(Place::Json(steps)));
    assert_eq!(merge.file().unwrap(), None);
    for (side, whole) in SIDES.into_iter().zip([BRIDGE, &ours, &theirs]) {
        assert_eq!(merge.preview(side).unwrap(), whole.as_bytes());
    }
    for (side, whole) in SIDES.into_iter().zip([BRIDGE, &ours, &theirs]) {
        merge.answer(0, side);
        assert_eq!(merge.open(), 0);
        assert_eq!(text(&merge), whole);
    }
}

#[test]
fn what_one_deleted_and_the_other_changed_is_asked_about() {
    let lamp = item(BRIDGE, "Lamp");
    let ours = with(BRIDGE, &format!(",\n{lamp}"), "");
    let theirs = with(BRIDGE, "\"Brightness\": 2", "\"Brightness\": 3");
    let mut merge = join("Bridge.model.json", [BRIDGE, &ours, &theirs]);
    assert_eq!(
        asked(&merge),
        [
            "Bridge.Lamp (Part): ours deleted it, and theirs changed it, or something in it, or \
          refers to it"
        ]
    );
    for (side, whole) in SIDES.into_iter().zip([BRIDGE, &ours, &theirs]) {
        merge.answer(0, side);
        assert_eq!(text(&merge), whole);
    }
    // What the other did not touch goes without a word.
    let theirs = with(BRIDGE, "[4, 1, 20]", "[6, 1, 20]");
    let merge = join("Bridge.model.json", [BRIDGE, &ours, &theirs]);
    assert_eq!(text(&merge), with(&ours, "[4, 1, 20]", "[6, 1, 20]"));
    let merge = join("Bridge.model.json", [BRIDGE, &theirs, &ours]);
    assert_eq!(text(&merge), with(&ours, "[4, 1, 20]", "[6, 1, 20]"));
}

#[test]
fn a_rename_and_a_move_are_followed() {
    // Ours renames the lamp and puts the rail in it, and theirs changes both.
    let rail = item(BRIDGE, "Rail");
    let ours = with(BRIDGE, &format!("{rail}\n"), "");
    let moved: Vec<String> = rail
        .trim_end_matches(',')
        .lines()
        .map(|line| format!("    {line}"))
        .collect();
    let light = "            \"Brightness\": 2\n          }\n        }";
    let ours = with(&ours, light, &format!("{light},\n{}", moved.join("\n")));
    let ours = with(&ours, "\"Lamp\"", "\"Lantern\"");
    let theirs = with(BRIDGE, "[1, 2, 20]", "[1, 3, 20]");
    let theirs = with(&theirs, "\"Neon\"", "\"Glass\"");
    let merge = join("Bridge.model.json", [BRIDGE, &ours, &theirs]);
    let joined = with(&ours, "[1, 2, 20]", "[1, 3, 20]");
    assert_eq!(text(&merge), with(&joined, "\"Neon\"", "\"Glass\""));
    // The other way round, the moved item is set in as deep as it is put.
    let merge = join("Bridge.model.json", [BRIDGE, &theirs, &ours]);
    assert_eq!(text(&merge), with(&joined, "\"Neon\"", "\"Glass\""));
}

#[test]
fn both_renamed_or_moved_it_is_asked_about() {
    let [ours, theirs] =
        ["Lantern", "Light pole"].map(|to| with(BRIDGE, "\"Lamp\"", &format!("\"{to}\"")));
    let merge = join("Bridge.model.json", [BRIDGE, &ours, &theirs]);
    assert_eq!(
        asked(&merge),
        [
            "Bridge.Lantern (Part): the name is \"Lantern\" in ours and \"Light pole\" in theirs, \
          and was \"Lamp\""
        ]
    );
}

fn folder(name: &str, children: &str) -> String {
    format!("{{\"name\": \"{name}\", \"className\": \"Folder\", \"children\": [{children}]}}")
}

fn part(name: &str, size: u32) -> String {
    format!(
        "{{\"name\": \"{name}\", \"className\": \"Part\", \"properties\": {{\"Size\": [{size}, 1, 1]}}}}"
    )
}

fn model(children: &[String]) -> String {
    let children = children.join(", ");
    format!("{{\"className\": \"Model\", \"children\": [{children}]}}")
}

#[test]
fn two_moved_into_each_other_are_asked_about_together() {
    let (a, b) = (part("InA", 2), part("InB", 3));
    let common = model(&[folder("A", &a), folder("B", &b)]);
    let ours = model(&[folder("B", &format!("{b}, {}", folder("A", &a)))]);
    let theirs = model(&[folder("A", &format!("{a}, {}", folder("B", &b)))]);
    let mut merge = join("M.model.json", [&common, &ours, &theirs]);
    assert_eq!(merge.questions().len(), 1, "{:?}", asked(&merge));
    assert_eq!(merge.questions()[0].what, What::Parent);
    for (side, whole) in SIDES.into_iter().zip([&common, &ours, &theirs]) {
        merge.answer(0, side);
        assert_eq!(plain(&text(&merge)), plain(whole));
    }
}

#[test]
fn several_alike_are_told_apart() {
    let all = [1, 2, 3, 4].map(|size| part("Plank", size));
    let common = model(&all);
    // Ours deletes the first, and theirs changes the last and adds one.
    let ours = model(&all[1..]);
    let changed = with(&all[3], "Size\": [4, 1, 1]", "Size\": [4, 1, 9]");
    let mut theirs = all.to_vec();
    theirs[3] = changed.clone();
    theirs.insert(1, part("Plank", 7));
    let merge = join("M.model.json", [&common, &ours, &model(&theirs)]);
    let expected = [part("Plank", 7), all[1].clone(), all[2].clone(), changed];
    assert_eq!(text(&merge), model(&expected));
}

#[test]
fn what_both_added_is_kept_and_what_both_added_alike_is_one() {
    let base = [part("Base", 9)];
    let add = |more: &[String]| model(&[&base[..], more].concat());
    let ours = add(&[part("Coin", 1), part("Same", 5)]);
    let theirs = add(&[part("Coin", 2), part("Same", 5)]);
    let merge = join("M.model.json", [&model(&base), &ours, &theirs]);
    let expected = |a, b| add(&[part("Coin", a), part("Coin", b), part("Same", 5)]);
    let joined = text(&merge);
    assert!(
        joined == expected(1, 2) || joined == expected(2, 1),
        "{joined}"
    );
}

#[test]
fn a_file_that_both_added_is_joined_by_name() {
    let ours = model(&[part("A", 1), part("B", 2)]);
    let theirs = model(&[part("A", 1), part("B", 3), part("C", 4)]);
    let mut merge = join("M.model.json", ["", &ours, &theirs]);
    assert_eq!(
        asked(&merge),
        ["M.B (Part): Size is [2, 1, 1] in ours and [3, 1, 1] in theirs"]
    );
    merge.answer(0, Side::Theirs);
    assert_eq!(text(&merge), theirs);
}

#[test]
fn references_lead_to_the_same_instance() {
    let seat = |id: &str| format!("{{\"name\": \"Seat\", \"className\": \"Part\"{id}}}");
    let with_id = ", \"attributes\": {\"Rojo_Id\": \"the-seat\"}";
    let weld = |to: &str| {
        format!(
            "{{\"name\": \"Weld\", \"className\": \"Weld\", \"attributes\": {{\"Rojo_Target_Part0\": \"{to}\"}}}}"
        )
    };
    let common = model(&[seat(""), part("Base", 3)]);
    // Ours renames the seat. Theirs gives it an id, and refers to it.
    let renamed = with(&seat(""), "\"Seat\"", "\"Bench\"");
    let ours = model(&[renamed.clone(), part("Base", 4)]);
    let theirs = model(&[seat(with_id), part("Base", 3), weld("the-seat")]);
    let common = with(
        &common,
        "\"Seat\", \"className\": \"Part\"",
        "\"Seat\", \"className\": \"Part\", \"properties\": {\"Transparency\": 0.5}",
    );
    let ours = with(
        &ours,
        "\"Bench\", \"className\": \"Part\"",
        "\"Bench\", \"className\": \"Part\", \"properties\": {\"Transparency\": 0.5}",
    );
    let theirs = with(
        &theirs,
        "\"Seat\", \"className\": \"Part\"",
        "\"Seat\", \"className\": \"Part\", \"properties\": {\"Transparency\": 0.5}",
    );
    let merge = join("M.model.json", [&common, &ours, &theirs]);
    let joined = plain(&text(&merge));
    assert!(joined.contains("Bench"), "{joined}");
    assert_eq!(joined.matches("the-seat").count(), 2, "{joined}");

    // Where ours deleted it, the new reference keeps it from going without a word.
    let ours = model(&[part("Base", 3)]);
    let mut merge = join("M.model.json", [&common, &ours, &theirs]);
    assert_eq!(merge.questions()[0].what, What::Deleted { by: Side::Ours });
    merge.answer(0, Side::Ours);
    let joined = text(&merge);
    assert!(
        joined.contains("Weld") && !joined.contains("the-seat"),
        "{joined}"
    );
}

#[test]
fn two_ids_for_one_instance_are_asked_about_and_references_follow() {
    let version = |id: &str, name: &str| {
        let ids = match id {
            "" => String::new(),
            id => format!(", \"attributes\": {{\"Rojo_Id\": \"{id}\"}}"),
        };
        let seat = format!("{{\"name\": \"Seat\", \"className\": \"Seat\"{ids}}}");
        let mut all = vec![seat];
        if !id.is_empty() {
            all.push(format!(
                "{{\"name\": \"{name}\", \"className\": \"ObjectValue\", \"attributes\": {{\"Rojo_Target_Value\": \"{id}\"}}}}"
            ));
        }
        model(&all)
    };
    let versions = [
        version("", ""),
        version("one", "Ours"),
        version("two", "Theirs"),
    ];
    let mut merge = join("M.model.json", versions.each_ref().map(String::as_str));
    assert_eq!(merge.questions().len(), 1, "{:?}", asked(&merge));
    for (side, id) in [(Side::Ours, "one"), (Side::Theirs, "two")] {
        merge.answer(0, side);
        assert_eq!(text(&merge).matches(&format!("\"{id}\"")).count(), 3);
    }
}

#[test]
fn views_of_one_value_are_asked_about_together() {
    let version = |said: &str| format!("{{\"className\": \"Part\", \"properties\": {{{said}}}}}");
    let common = version("\"Position\": {\"Vector3\": [0, 1, 0]}");
    let ours = version("\"Position\": {\"Vector3\": [0, 5, 0]}");
    let theirs = version("\"CFrame\": [0, 1, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1]");
    let mut merge = join("P.model.json", [&common, &ours, &theirs]);
    assert_eq!(merge.questions().len(), 1, "{:?}", asked(&merge));
    assert_eq!(
        merge.questions()[0].what,
        What::Property("CFrame".to_owned())
    );
    for (side, whole) in SIDES.into_iter().zip([&common, &ours, &theirs]) {
        merge.answer(0, side);
        assert_eq!(text(&merge), *whole);
    }
}

#[test]
fn tags_and_attributes_are_joined_one_by_one() {
    let version = |tags: &str, attributes: &str| {
        format!(
            "{{\"className\": \"Part\", \"properties\": {{\"Tags\": [{tags}]}}, \"attributes\": {{{attributes}}}}}"
        )
    };
    let common = version("\"a\", \"b\"", "\"Speed\": 1, \"Team\": \"red\"");
    let ours = version("\"b\", \"c\"", "\"Speed\": 2, \"Team\": \"red\"");
    let theirs = version(
        "\"a\", \"b\", \"d\"",
        "\"Speed\": 1, \"Team\": \"blue\", \"Uses\": 3",
    );
    let merge = join("P.model.json", [&common, &ours, &theirs]);
    assert_eq!(
        text(&merge),
        version(
            "\"b\", \"c\", \"d\"",
            "\"Speed\": 2, \"Team\": \"blue\", \"Uses\": 3"
        )
    );
}

#[test]
fn another_class_goes_with_all_that_is_stated_of_it() {
    let ours = with(
        BRIDGE,
        "\"Lamp\",\n      \"className\": \"Part\"",
        "\"Lamp\",\n      \"className\": \"WedgePart\"",
    );
    let theirs = with(BRIDGE, "\"Neon\"", "\"Glass\"");
    let merge = join("Bridge.model.json", [BRIDGE, &ours, &theirs]);
    // Another class is another instance, which ours has in the place of the lamp.
    assert_eq!(merge.questions().len(), 1, "{:?}", asked(&merge));
    let (ours, theirs) = (
        with(
            BRIDGE,
            "\"className\": \"Model\"",
            "\"className\": \"Folder\"",
        ),
        with(
            BRIDGE,
            "\"Model\",",
            "\"Model\",\n  \"properties\": {\n    \"LevelOfDetail\": \"StreamingMesh\"\n  },",
        ),
    );
    let mut merge = join("Bridge.model.json", [BRIDGE, &ours, &theirs]);
    assert_eq!(merge.questions()[0].what, What::Class);
    for (side, whole) in SIDES.into_iter().zip([BRIDGE, &ours, &theirs]) {
        merge.answer(0, side);
        assert_eq!(text(&merge), whole);
    }
}

#[test]
fn what_is_not_known_and_how_a_file_is_written_stay() {
    let common = "// The lamp\n{\r\n\t\"className\": \"Part\",\r\n\t\"note\": {\"by\": \"Ada\"},\r\n\t\"properties\": {\r\n\t\t\"Size\": [\r\n\t\t\t1.0,\r\n\t\t\t2.50,\r\n\t\t\t3\r\n\t\t]\r\n\t}\r\n}";
    let ours = with(common, "Ada", "Bea");
    // Theirs is from a tool that writes it in another way.
    let theirs = "// The lamp\n{\"className\": \"Part\", \"note\": {\"by\": \"Ada\"}, \"properties\": {\"Anchored\": true, \"Size\": [1, 2.5, 4]}, \"todo\": 1}";
    let merge = join("Lamp.model.json", [common, &ours, theirs]);
    let joined = with(&ours, "\t\t\t3\r", "\t\t\t4\r");
    let joined = with(
        &joined,
        "\t\t\"Size\"",
        "\t\t\"Anchored\": true,\r\n\t\t\"Size\"",
    );
    let joined = with(&joined, "\r\n\t}\r\n}", "\r\n\t},\r\n\t\"todo\": 1\r\n}");
    assert_eq!(text(&merge), joined);
    // A comment of theirs is not lost in silence.
    let ours = with(&ours, "// The lamp", "// The lamp by the door");
    let theirs = with(theirs, "// The lamp", "// The old lamp");
    let mut merge = join("Lamp.model.json", [common, &ours, &theirs]);
    assert_eq!(merge.questions()[0].what, What::Comments);
    merge.answer(0, Side::Theirs);
    let joined = text(&merge);
    assert!(
        joined.starts_with("// The old lamp") && joined.contains("Bea"),
        "{joined}"
    );
}

#[test]
fn a_meta_file_and_a_project_file_are_joined() {
    let merge = join(
        "Main.meta.json",
        [
            "{\n  \"properties\": {\n    \"Enabled\": false\n  }\n}\n",
            "{\n  \"id\": \"main\",\n  \"properties\": {\n    \"Enabled\": false\n  }\n}\n",
            "{\n  \"attributes\": {\n    \"Speed\": 2\n  }\n}\n",
        ],
    );
    assert_eq!(
        text(&merge),
        "{\n  \"id\": \"main\",\n  \"attributes\": {\n    \"Speed\": 2\n  }\n}\n"
    );

    let common = r#"{
  "name": "Game",
  "tree": {
    "$className": "DataModel",
    "Lighting": {
      "$properties": {
        "Brightness": 2
      }
    },
    "Workspace": {
      "$path": "world/Workspace"
    }
  }
}
"#;
    let ours = with(common, "\"Brightness\": 2", "\"Brightness\": 3");
    let ours = with(
        &ours,
        "  \"name\": \"Game\",",
        "  \"name\": \"Game\",\n  \"servePort\": 4000,",
    );
    let node = "    \"ServerStorage\": {\n      \"$path\": \"src/ServerStorage\"\n    },\n";
    let theirs = with(
        common,
        "    \"Workspace\"",
        &format!("{node}    \"Workspace\""),
    );
    let theirs = with(
        &theirs,
        "\"Brightness\": 2",
        "\"Brightness\": 2,\n        \"ClockTime\": 9",
    );
    let merge = join("default.project.json", [common, &ours, &theirs]);
    let joined = with(
        &ours,
        "    \"Workspace\"",
        &format!("{node}    \"Workspace\""),
    );
    let joined = with(
        &joined,
        "\"Brightness\": 3",
        "\"Brightness\": 3,\n        \"ClockTime\": 9",
    );
    assert_eq!(text(&merge), joined);

    let ours = with(common, "world/Workspace", "maps/one");
    let theirs = with(common, "world/Workspace", "maps/two");
    let merge = join("default.project.json", [common, &ours, &theirs]);
    assert_eq!(
        asked(&merge),
        [
            "Workspace (Workspace): \"$path\" is \"maps/one\" in ours and \"maps/two\" in theirs, \
          and was \"world/Workspace\""
        ]
    );
}

#[test]
fn files_that_cannot_be_joined_are_refused() {
    let classes = class_db();
    let refused = |name: &str, versions: [&str; 3]| {
        let versions = versions.map(str::as_bytes);
        merge(Path::new(name), versions, &classes)
            .unwrap_err()
            .to_string()
    };
    assert!(refused("a.luau", ["", "", ""]).contains("not a file of instances"));
    assert!(refused("a.model.jsonc", ["", "", ""]).contains(".jsonc"));
    let damaged = refused("a.model.json", ["{}", "{}", "{\n<<<<<<< ours"]);
    assert!(
        damaged.contains("in their version") && damaged.contains(":2:"),
        "{damaged}"
    );
    assert!(refused("a.rbxm", ["x", "y", "z"]).contains("neither a binary"));
}

// Trees by chance.

/// Numbers that are the same each time.
struct Chance(u64);

impl Chance {
    fn below(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % most
    }
}

#[derive(Clone, Debug)]
struct Tree {
    /// For a test to know it by, and in no file.
    key: usize,
    name: String,
    class: &'static str,
    /// `Transparency`, and attributes.
    numbers: BTreeMap<&'static str, usize>,
    /// The key of what an `ObjectValue` refers to.
    to: Option<usize>,
    children: Vec<Tree>,
}

const NAMES: [&str; 4] = ["A", "B", "C", "D"];
const NUMBERS: [&str; 4] = ["Transparency", "Speed", "Uses", "Worth"];

impl Tree {
    fn by_chance(chance: &mut Chance, key: &mut usize, deep: usize) -> Tree {
        *key += 1;
        let class = ["Part", "Folder", "ObjectValue"][chance.below(3)];
        let mut tree = Tree {
            key: *key,
            name: NAMES[chance.below(4)].to_owned(),
            class,
            numbers: BTreeMap::new(),
            to: (class == "ObjectValue").then(|| 1 + chance.below(*key)),
            children: Vec::new(),
        };
        for _ in 0..chance.below(4) {
            tree.change(chance);
        }
        for _ in 0..if deep > 0 { chance.below(4) } else { 0 } {
            tree.children.push(Tree::by_chance(chance, key, deep - 1));
        }
        tree
    }

    fn change(&mut self, chance: &mut Chance) {
        let name = NUMBERS[chance.below(4)];
        if name == "Transparency" && self.class != "Part" {
            return;
        }
        self.numbers.insert(name, 1 + chance.below(90));
    }

    fn count(&self) -> usize {
        1 + self.children.iter().map(Tree::count).sum::<usize>()
    }

    /// The `index`th below the top, in order.
    fn at(&mut self, index: &mut usize) -> Option<&mut Tree> {
        for child in &mut self.children {
            if *index == 0 {
                return Some(child);
            }
            *index -= 1;
            if let Some(found) = child.at(index) {
                return Some(found);
            }
        }
        None
    }

    fn take(&mut self, index: &mut usize) -> Option<Tree> {
        for at in 0..self.children.len() {
            if *index == 0 {
                return Some(self.children.remove(at));
            }
            *index -= 1;
            if let Some(found) = self.children[at].take(index) {
                return Some(found);
            }
        }
        None
    }

    /// One change: of a number, a name or an order, or something added, deleted or moved.
    fn edit(&mut self, chance: &mut Chance, key: &mut usize) {
        let count = self.count();
        let mut index = chance.below(count.max(2) - 1);
        match chance.below(8) {
            0 => drop(self.take(&mut index)),
            1 => {
                let Some(taken) = self.take(&mut index) else {
                    return;
                };
                let mut index = chance.below(self.count());
                let to = if index == 0 {
                    self
                } else {
                    index -= 1;
                    self.at(&mut index).unwrap()
                };
                let at = chance.below(to.children.len() + 1);
                to.children.insert(at, taken);
            }
            2 => {
                let new = Tree::by_chance(chance, key, 1);
                let to = self.at(&mut index);
                if let Some(to) = to {
                    to.children.push(new);
                }
            }
            3 => {
                if let Some(at) = self.at(&mut index) {
                    at.name = format!("New{}", chance.below(50));
                }
            }
            4 => self.children.reverse(),
            _ => {
                if let Some(at) = self.at(&mut index) {
                    at.change(chance);
                }
            }
        }
    }

    fn keys(&self, found: &mut Vec<usize>) {
        found.push(self.key);
        self.children.iter().for_each(|child| child.keys(found));
    }

    fn json(&self, wanted: &[usize], is_top: bool) -> serde_json::Value {
        let mut fields = serde_json::Map::new();
        let (mut properties, mut attributes) = (serde_json::Map::new(), serde_json::Map::new());
        for (name, number) in &self.numbers {
            if *name == "Transparency" {
                properties.insert((*name).to_owned(), (*number as f64 / 100.0).into());
            } else {
                attributes.insert((*name).to_owned(), (*number).into());
            }
        }
        if let Some(to) = self.to {
            attributes.insert("Rojo_Target_Value".to_owned(), format!("id{to}").into());
        }
        if wanted.contains(&self.key) {
            attributes.insert("Rojo_Id".to_owned(), format!("id{}", self.key).into());
        }
        if !is_top {
            fields.insert("name".to_owned(), self.name.as_str().into());
        }
        fields.insert("className".to_owned(), self.class.into());
        for (name, of) in [("properties", properties), ("attributes", attributes)] {
            if !of.is_empty() {
                fields.insert(name.to_owned(), of.into());
            }
        }
        if !self.children.is_empty() {
            let children = self.children.iter().map(|child| child.json(wanted, false));
            fields.insert("children".to_owned(), children.collect());
        }
        fields.into()
    }

    fn wanted(&self, found: &mut Vec<usize>) {
        found.extend(self.to);
        self.children.iter().for_each(|child| child.wanted(found));
    }

    /// As a JSON model.
    fn text(&self) -> Vec<u8> {
        let mut wanted = Vec::new();
        self.wanted(&mut wanted);
        let text = serde_json::to_string_pretty(&self.json(&wanted, true)).unwrap();
        format!("{text}\n").into_bytes()
    }

    /// As a binary model.
    fn binary(&self, with_ids: bool) -> Vec<u8> {
        let mut dom = WeakDom::new(InstanceBuilder::new("Folder"));
        let mut made = BTreeMap::new();
        let mut left = vec![(self, dom.root_ref())];
        while let Some((tree, parent)) = left.pop() {
            let mut attributes = Attributes::new();
            let mut instance = InstanceBuilder::new(tree.class).with_name(tree.name.as_str());
            for (name, number) in &tree.numbers {
                if *name == "Transparency" {
                    instance.add_property(*name, *number as f32 / 100.0);
                } else {
                    attributes.insert((*name).to_owned(), (*number as f64).into());
                }
            }
            if with_ids {
                let id = UniqueId::new(tree.key as u32, 1, 1);
                instance.add_property("UniqueId", id);
            }
            instance.add_property("Attributes", attributes);
            let id = dom.insert(parent, instance);
            made.insert(tree.key, (id, tree.to));
            left.extend(tree.children.iter().map(|child| (child, id)));
        }
        // They were made from the last to the first.
        let mut left = vec![(self, made[&self.key].0)];
        while let Some((tree, id)) = left.pop() {
            for child in &tree.children {
                let child_id = made[&child.key].0;
                dom.transfer_within(child_id, id);
                left.push((child, child_id));
            }
        }
        for (id, to) in made.values() {
            if let Some((to, _)) = to.and_then(|to| made.get(&to)) {
                let instance = dom.get_by_ref_mut(*id).unwrap();
                instance.properties.insert("Value".into(), (*to).into());
            }
        }
        write_dom(&dom, dom.root().children(), Format::Binary).unwrap()
    }
}

/// A JSON file with its fields in order and no space.
fn plain(text: &str) -> String {
    serde_json::from_str::<serde_json::Value>(text)
        .unwrap()
        .to_string()
}

/// A model file as lines: each instance's place, name, class and what is stated of it.
fn lines(bytes: &[u8]) -> String {
    let dom = read_dom(bytes).unwrap();
    let mut numbers: HashMap<Ref, usize> = HashMap::new();
    let all: Vec<_> = dom.descendants().collect();
    for (at, instance) in all.iter().enumerate() {
        numbers.insert(instance.referent(), at);
    }
    let mut lines = String::new();
    for instance in all {
        let mut stated: Vec<String> = Vec::new();
        for (name, value) in &instance.properties {
            stated.push(match value {
                // Stated only since another of its class states it.
                Variant::Float32(0.0) => continue,
                Variant::Ref(to) => format!("{name}={:?}", numbers.get(to)),
                Variant::Attributes(all) => format!("{all:?}"),
                other => format!("{name}={other:?}"),
            });
        }
        stated.sort();
        let parent = numbers.get(&instance.parent());
        lines += &format!(
            "{parent:?} {} {} {stated:?}\n",
            instance.name, instance.class
        );
    }
    lines
}

fn mirrored(side: Side) -> Side {
    match side {
        Side::Ours => Side::Theirs,
        Side::Theirs => Side::Ours,
        Side::Common => Side::Common,
    }
}

/// Joins trees by chance, as `write` writes them, and compares what comes of it by `read`.
fn by_chance(
    name: &str,
    write: impl Fn(&Tree) -> Vec<u8>,
    read: impl Fn(&[u8]) -> String,
    touch: impl Fn(Vec<u8>) -> Vec<u8>,
) {
    let classes = class_db();
    let (mut joined_plainly, mut questions) = (0, 0);
    for seed in 1..=1000u64 {
        let chance = &mut Chance(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut key = 0;
        let mut tree = Tree::by_chance(chance, &mut key, 3);
        (tree.class, tree.to) = ("Folder", None);
        tree.numbers.remove("Transparency");
        let (mut ours, mut theirs) = (tree.clone(), tree.clone());
        for side in [&mut ours, &mut theirs] {
            for _ in 0..1 + chance.below(4) {
                side.edit(chance, &mut key);
            }
        }
        let [common, ours_file, theirs_file] = [&tree, &ours, &theirs].map(&write);
        if common == ours_file || common == theirs_file {
            continue;
        }
        let join = |versions: [&[u8]; 3]| join_as(name, versions, &classes);
        let all = |merge: &Merge| merge.file().unwrap().unwrap();

        // With one side as it was, by other bytes, it is the other side.
        let same = touch(common.clone());
        let merge = join([&common, &ours_file, &same]);
        assert_eq!(merge.questions().len(), 0, "{seed}: {:?}", asked(&merge));
        assert_eq!(all(&merge), ours_file, "{seed}");
        let merge = join([&common, &same, &theirs_file]);
        assert_eq!(merge.questions().len(), 0, "{seed}: {:?}", asked(&merge));
        assert_eq!(read(&all(&merge)), read(&theirs_file), "{seed}");
        let merge = join([&common, &ours_file, &touch(ours_file.clone())]);
        assert_eq!(merge.questions().len(), 0, "{seed}: {:?}", asked(&merge));
        assert_eq!(all(&merge), ours_file, "{seed}");

        // With the sides swapped it is the same tree.
        let mut merge = join([&common, &ours_file, &theirs_file]);
        let mut swapped = join([&common, &theirs_file, &ours_file]);
        let count = merge.questions().len();
        assert_eq!(
            count,
            swapped.questions().len(),
            "{seed}: {:#?} {:#?}\n{}\n{}\n{}",
            asked(&merge),
            asked(&swapped),
            read(&common),
            read(&ours_file),
            read(&theirs_file)
        );
        questions += count;
        joined_plainly += usize::from(count == 0);
        for side in SIDES {
            let (a, b) = (merge.preview(side), swapped.preview(mirrored(side)));
            assert_eq!(
                read(&a.unwrap()),
                read(&b.unwrap()),
                "{seed} {side:?}\n{:?}\n{}\n{}\n{}",
                merge.questions(),
                read(&common),
                read(&ours_file),
                read(&theirs_file)
            );
        }
        while merge.open() > 0 {
            let at = merge.questions().iter().position(|it| it.answer.is_none());
            merge.answer(at.unwrap(), SIDES[chance.below(3)]);
        }
        read(&all(&merge));
        while swapped.open() > 0 {
            let at = swapped
                .questions()
                .iter()
                .position(|it| it.answer.is_none());
            swapped.answer(at.unwrap(), Side::Ours);
        }

        // Without a question, nothing that one side added is lost.
        if count == 0 {
            let keys = |tree: &Tree| {
                let mut keys = Vec::new();
                tree.keys(&mut keys);
                keys
            };
            let [was, of_ours, of_theirs] = [&tree, &ours, &theirs].map(keys);
            let mut expected = of_ours.len();
            expected += of_theirs.iter().filter(|key| !was.contains(key)).count();
            expected -= was
                .iter()
                .filter(|key| of_ours.contains(key) && !of_theirs.contains(key))
                .count();
            let found = merge.instances(Side::Ours).len();
            // One with nothing to know it by that was renamed is taken for another.
            assert!(found >= expected, "{seed}: {found} {expected}");
        }
    }
    assert!(
        joined_plainly > 100 && questions > 50,
        "{joined_plainly} {questions}"
    );
}

#[test]
fn json_models_by_chance() {
    by_chance(
        "Tree.model.json",
        Tree::text,
        |bytes| plain(std::str::from_utf8(bytes).unwrap()),
        |mut bytes| {
            bytes.push(b'\n');
            bytes
        },
    );
}

#[test]
fn binary_models_by_chance() {
    by_chance(
        "Tree.rbxm",
        |tree| tree.binary(false),
        lines,
        |mut bytes| {
            // What follows its end is not read.
            bytes.push(0);
            bytes
        },
    );
}

/// What is known of each instance of a tree whose names are all different: what it is in,
/// and its numbers.
type Known = BTreeMap<String, (String, BTreeMap<&'static str, usize>)>;

fn known(tree: &Tree, parent: &str, found: &mut Known) {
    let of = (parent.to_owned(), tree.numbers.clone());
    assert!(found.insert(tree.name.clone(), of).is_none());
    for child in &tree.children {
        known(child, &tree.name, found);
    }
}

fn name_by_key(tree: &mut Tree) {
    tree.name = format!("N{}", tree.key);
    tree.children.iter_mut().for_each(name_by_key);
}

/// What a value becomes, or that both changed it differently.
fn three<T: PartialEq>(common: T, ours: T, theirs: T) -> Result<T, ()> {
    match () {
        () if ours == theirs || theirs == common => Ok(ours),
        () if ours == common => Ok(theirs),
        () => Err(()),
    }
}

/// What a join of trees with names of their own must give, and nothing where it must ask.
fn expected(common: &Known, ours: &Known, theirs: &Known) -> Option<Known> {
    let mut joined = Known::new();
    let all = common.keys().chain(ours.keys()).chain(theirs.keys());
    for name in all.collect::<std::collections::BTreeSet<_>>() {
        let of = match (common.get(name), ours.get(name), theirs.get(name)) {
            (None, Some(added), None) | (None, None, Some(added)) => added.clone(),
            (Some(was), Some(ours), Some(theirs)) => {
                let parent = three(&was.0, &ours.0, &theirs.0).ok()?;
                let mut numbers = BTreeMap::new();
                for number in NUMBERS {
                    let [was, ours, theirs] = [was, ours, theirs].map(|of| of.1.get(number));
                    if let Some(number_is) = three(was, ours, theirs).ok()? {
                        numbers.insert(number, *number_is);
                    }
                }
                (parent.clone(), numbers)
            }
            (Some(was), Some(kept), None) | (Some(was), None, Some(kept)) if was != kept => {
                return None
            }
            _ => continue,
        };
        joined.insert(name.clone(), of);
    }
    // What something was put in is not to be gone, and nothing is in itself.
    for name in joined.keys() {
        let mut at = name;
        for _ in 0..=joined.len() {
            at = joined.get(at).map(|of| &of.0)?;
            if at == "N1" {
                break;
            }
        }
        if at != "N1" && name != "N1" {
            return None;
        }
    }
    Some(joined)
}

/// With an id in each instance, as Studio saves them, so that it is known which is which.
#[test]
fn nothing_is_lost_without_a_question() {
    let classes = class_db();
    let (mut joined, mut asked_of) = (0, 0);
    for seed in 1..=3000u64 {
        let chance = &mut Chance(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut key = 0;
        let mut tree = Tree::by_chance(chance, &mut key, 3);
        (tree.class, tree.to) = ("Folder", None);
        tree.numbers.remove("Transparency");
        let (mut ours, mut theirs) = (tree.clone(), tree.clone());
        for side in [&mut ours, &mut theirs] {
            for _ in 0..1 + chance.below(5) {
                side.edit(chance, &mut key);
            }
        }
        let known = [&mut tree, &mut ours, &mut theirs].map(|tree| {
            name_by_key(tree);
            let mut found = Known::new();
            known(tree, "", &mut found);
            found
        });
        let files = [&tree, &ours, &theirs].map(|tree| tree.binary(true));
        let merge = join_as("T.rbxm", files.each_ref().map(Vec::as_slice), &classes);
        // The top is "N1", and is in nothing.
        let expected = {
            let [mut common, mut ours, mut theirs] = known.clone();
            for of in [&mut common, &mut ours, &mut theirs] {
                of.get_mut("N1").unwrap().0 = "N1".to_owned();
            }
            expected(&common, &ours, &theirs)
        };
        let only_order = merge.questions().iter().all(|it| it.what == What::Order);
        let refers = merge.questions().iter().all(|it| {
            // A new reference to what the other deleted, which `expected` does not know of.
            it.what == What::Order || matches!(it.what, What::Deleted { .. })
        });
        let Some(expected) = expected else {
            assert!(
                !only_order,
                "{seed}: nothing was asked\n{}\n{}\n{}",
                lines(&files[0]),
                lines(&files[1]),
                lines(&files[2])
            );
            asked_of += 1;
            continue;
        };
        if !only_order {
            assert!(refers, "{seed}: {:?}", asked(&merge));
            continue;
        }
        joined += 1;
        let dom = read_dom(&merge.preview(Side::Ours).unwrap()).unwrap();
        let mut found = Known::new();
        for instance in dom.descendants().skip(1) {
            let parent = dom.get_by_ref(instance.parent()).unwrap();
            let parent = match instance.name.as_str() {
                "N1" => "N1".to_owned(),
                _ => parent.name.clone(),
            };
            let mut numbers = BTreeMap::new();
            for name in NUMBERS {
                let number = match instance.properties.get(&name.into()) {
                    Some(Variant::Float32(number)) => Some((number * 100.0).round() as usize),
                    _ => match instance.properties.get(&"Attributes".into()) {
                        Some(Variant::Attributes(all)) => match all.get(name) {
                            Some(Variant::Float64(number)) => Some(*number as usize),
                            _ => None,
                        },
                        _ => None,
                    },
                };
                numbers.extend(number.filter(|number| *number > 0).map(|it| (name, it)));
            }
            found.insert(instance.name.clone(), (parent, numbers));
        }
        assert_eq!(found, expected, "{seed}");
    }
    assert!(joined > 1000 && asked_of > 200, "{joined} {asked_of}");
}

// Model files.

fn file(top: InstanceBuilder, format: Format) -> Vec<u8> {
    let dom = WeakDom::new(InstanceBuilder::new("Folder").with_child(top));
    write_dom(&dom, dom.root().children(), format).unwrap()
}

#[test]
fn an_xml_model_is_joined_as_a_binary_one_is() {
    for (name, format) in [("M.rbxm", Format::Binary), ("M.rbxmx", Format::Xml)] {
        let version = |transparency: f32, anchored: bool, tag: &str| {
            let part = InstanceBuilder::new("Part")
                .with_name("Deck")
                .with_property("Transparency", transparency)
                .with_property("Anchored", anchored)
                .with_property("Tags", Tags::from(vec![tag.to_owned()]))
                .with_property("UniqueId", UniqueId::now().unwrap());
            let other = InstanceBuilder::new("Part").with_name("Other");
            file(
                InstanceBuilder::new("Model").with_children([part, other]),
                format,
            )
        };
        let versions = [
            version(0.5, false, "a"),
            version(0.25, false, "a"),
            version(0.5, true, "b"),
        ];
        let classes = class_db();
        let merge = join_as(name, versions.each_ref().map(Vec::as_slice), &classes);
        assert_eq!(asked(&merge), [""; 0]);
        let joined = read_dom(&merge.file().unwrap().unwrap()).unwrap();
        let deck = joined.descendants().find(|it| it.name == "Deck").unwrap();
        let get = |name: &str| deck.properties.get(&name.into()).cloned();
        assert_eq!(get("Transparency"), Some(0.25f32.into()));
        assert_eq!(get("Anchored"), Some(true.into()));
        assert_eq!(get("Tags"), Some(Tags::from(vec!["b".to_owned()]).into()));
    }
}

fn land(grid: &Grid, slots: Option<&Slots>, water: f32) -> Vec<u8> {
    let mut terrain = InstanceBuilder::new("Terrain")
        .with_name("Terrain")
        .with_property("SmoothGrid", BinaryString::from(grid.encode()))
        .with_property("WaterTransparency", water);
    if let Some(slots) = slots {
        terrain.add_property("Materials", SharedString::new(slots.encode()));
    }
    file(terrain, Format::Binary)
}

fn grid_of(bytes: &[u8]) -> (Grid, WeakDom) {
    let dom = read_dom(bytes).unwrap();
    let terrain = dom.get_by_ref(dom.root().children()[0]).unwrap();
    let grid = match terrain.properties.get(&"SmoothGrid".into()) {
        Some(Variant::BinaryString(bytes)) => Grid::decode(bytes.as_ref()).unwrap(),
        other => panic!("{other:?}"),
    };
    (grid, dom)
}

#[test]
fn terrain_is_joined_voxel_by_voxel_and_asked_about_by_area() {
    let classes = class_db();
    let mut common = Grid::new();
    common.fill([0, 0, 0], [60, 3, 60], Voxel::full(Material::GRASS));
    let sand = Voxel::full(Material(6));
    let rock = Voxel::full(Material(5));
    let (mut ours, mut theirs) = (common.clone(), common.clone());
    ours.fill([2, 4, 2], [4, 6, 4], sand);
    theirs.fill([40, 0, 40], [45, 3, 45], Voxel::EMPTY);
    let files = [
        land(&common, None, 0.5),
        land(&ours, None, 0.25),
        land(&theirs, None, 0.5),
    ];
    let merge = join_as(
        "Terrain.rbxm",
        files.each_ref().map(Vec::as_slice),
        &classes,
    );
    assert_eq!(asked(&merge), [""; 0]);
    let (joined, dom) = grid_of(&merge.file().unwrap().unwrap());
    assert_eq!(joined.voxel([3, 5, 3]), sand);
    assert_eq!(joined.voxel([42, 1, 42]), Voxel::EMPTY);
    assert_eq!(joined.voxel([20, 1, 20]), Voxel::full(Material::GRASS));
    let terrain = dom.get_by_ref(dom.root().children()[0]).unwrap();
    let water = terrain.properties.get(&"WaterTransparency".into());
    assert_eq!(water, Some(&0.25f32.into()));

    // Both build in one spot.
    theirs.fill([3, 4, 3], [3, 4, 3], rock);
    let files = [
        land(&common, None, 0.5),
        land(&ours, None, 0.5),
        land(&theirs, None, 0.5),
    ];
    let mut merge = join_as(
        "Terrain.rbxm",
        files.each_ref().map(Vec::as_slice),
        &classes,
    );
    assert_eq!(
        asked(&merge),
        ["Terrain: both changed 1 voxels of the ground between 12, 16, 12 and 16, 20, 16"]
    );
    merge.answer(0, Side::Theirs);
    let (joined, _) = grid_of(&merge.file().unwrap().unwrap());
    assert_eq!(joined.voxel([3, 4, 3]), rock);
    assert_eq!(joined.voxel([2, 4, 2]), sand);
    assert!(!merge.borders().is_empty());
}

#[test]
fn material_slots_are_joined_with_the_terrain() {
    let classes = class_db();
    let mut common = Grid::new();
    common.fill([0, 0, 0], [30, 3, 30], Voxel::full(Material::GRASS));
    let of = |variant: &str, at: i32| {
        let mut slots = Slots::with_colors(NEW_PLACE_COLORS);
        let look = SlotLook {
            base: Material(6),
            variant: variant.to_owned(),
            color: [1, 2, 3],
        };
        assert!(slots.set(23, look));
        let mut grid = common.clone();
        grid.fill([at, 0, 0], [at, 3, 3], Voxel::full(Material(23)));
        land(&grid, Some(&slots), 0.5)
    };
    let files = [land(&common, None, 0.5), of("Lava", 2), of("Snowy", 20)];
    let merge = join_as(
        "Terrain.rbxm",
        files.each_ref().map(Vec::as_slice),
        &classes,
    );
    assert_eq!(asked(&merge), [""; 0]);
    let moved = merge.moved_slots();
    assert_eq!((moved[0].from, moved[0].to), (23, 24));
    let (joined, _) = grid_of(&merge.file().unwrap().unwrap());
    assert_eq!(joined.voxel([2, 0, 0]).material, Material(23));
    assert_eq!(joined.voxel([20, 0, 0]).material, Material(24));
}
