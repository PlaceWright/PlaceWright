//! Which parts each `Highlight` marks, read from small trees built by hand and from the
//! place in `fixtures/places/07-highlight`.
#![allow(clippy::disallowed_methods)]

use std::collections::BTreeSet;
use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::{Block, Color, Highlight, MOST_HIGHLIGHTS};
use placewright_scene::blocks_and_highlights;

struct Tree {
    model: DataModel,
    workspace: InstanceId,
    parts: usize,
}

impl Tree {
    fn new() -> Tree {
        let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
        let workspace = model.create_service("Workspace").unwrap();
        Tree {
            model,
            workspace,
            parts: 0,
        }
    }

    fn child(&mut self, class: &str, parent: InstanceId) -> InstanceId {
        let id = self.model.create(class).unwrap();
        self.model.set_parent(id, Some(parent)).unwrap();
        id
    }

    /// A part known by where it stands: the first at 0, the next at 1, and so on.
    fn part(&mut self, parent: InstanceId) -> InstanceId {
        let id = self.child("Part", parent);
        let at = CFrame::from_position([self.parts as f32, 0.0, 0.0]);
        self.set(id, "CFrame", Value::CFrame(at));
        self.parts += 1;
        id
    }

    fn set(&mut self, id: InstanceId, property: &str, value: Value) {
        self.model.set(id, property, value).unwrap();
    }

    fn adorn(&mut self, highlight: InstanceId, adornee: InstanceId) {
        self.set(highlight, "Adornee", Value::Instance(Some(adornee)));
    }

    fn read(&self) -> (Vec<Block>, Vec<Highlight>) {
        blocks_and_highlights(&self.model)
    }

    /// The parts each highlight marks, by where they stand.
    fn marked(&self) -> Vec<Vec<usize>> {
        let (blocks, highlights) = self.read();
        let at = |block: &usize| blocks[*block].transform.position[0] as usize;
        highlights
            .iter()
            .map(|highlight| {
                let mut marks: Vec<usize> = highlight.blocks.iter().map(at).collect();
                marks.sort_unstable();
                marks
            })
            .collect()
    }
}

#[test]
fn a_new_one_has_the_look_of_its_class() {
    let mut tree = Tree::new();
    let part = tree.part(tree.workspace);
    tree.child("Highlight", part);
    let (_, highlights) = tree.read();
    assert_eq!(
        highlights,
        [Highlight {
            fill: Color::new(1.0, 0.0, 0.0),
            fill_transparency: 0.5,
            outline: Color::WHITE,
            outline_transparency: 0.0,
            on_top: true,
            inside: None,
            blocks: vec![0],
        }]
    );
}

#[test]
fn every_property_is_read() {
    let mut tree = Tree::new();
    let part = tree.part(tree.workspace);
    let one = tree.child("Highlight", part);
    tree.set(one, "FillColor", Value::Color3([0.0, 0.5, 1.0]));
    tree.set(one, "FillTransparency", Value::Number(0.25));
    tree.set(one, "OutlineColor", Value::Color3([0.0, 1.0, 0.0]));
    tree.set(one, "OutlineTransparency", Value::Number(0.75));
    let occluded = tree
        .model
        .class_db()
        .enum_item("HighlightDepthMode", "Occluded")
        .unwrap()
        .value;
    let occluded = Value::enum_item("HighlightDepthMode", occluded);
    tree.set(one, "DepthMode", occluded);
    let (_, highlights) = tree.read();
    let read = &highlights[0];
    assert_eq!(read.fill, Color::new(0.0, 0.5, 1.0));
    assert_eq!(read.outline, Color::new(0.0, 1.0, 0.0));
    assert_eq!(
        (read.fill_transparency, read.outline_transparency),
        (0.25, 0.75)
    );
    assert!(!read.on_top);
    tree.set(one, "Enabled", Value::Bool(false));
    assert!(tree.read().1.is_empty());
}

#[test]
fn one_marks_its_parent_or_its_adornee() {
    let mut tree = Tree::new();
    let workspace = tree.workspace;
    let model = tree.child("Model", workspace);
    let first = tree.part(model);
    let folder = tree.child("Folder", model);
    tree.part(folder);
    let other = tree.part(workspace);
    // Not what is in a part it marks.
    tree.part(first);

    let one = tree.child("Highlight", model);
    assert_eq!(tree.marked(), [[0, 1, 3]]);
    tree.adorn(one, other);
    assert_eq!(tree.marked(), [[2]]);
    tree.adorn(one, first);
    assert_eq!(tree.marked(), [[0]]);
    // Neither a folder nor the whole world is marked.
    for parent in [folder, workspace] {
        tree.set(one, "Adornee", Value::Instance(None));
        tree.model.set_parent(one, Some(parent)).unwrap();
        assert!(tree.marked().is_empty());
        tree.adorn(one, parent);
        assert!(tree.marked().is_empty());
    }
    // It may be kept anywhere, and marks nothing once out of the tree.
    let storage = tree.model.create_service("ReplicatedStorage").unwrap();
    tree.model.set_parent(one, Some(storage)).unwrap();
    tree.adorn(one, model);
    assert_eq!(tree.marked(), [[0, 1, 3]]);
    tree.model.destroy(one).unwrap();
    assert!(tree.marked().is_empty());
}

#[test]
fn a_part_in_two_marked_models_shows_the_inner_one() {
    let mut tree = Tree::new();
    let outer = tree.child("Model", tree.workspace);
    tree.part(outer);
    let inner = tree.child("Model", outer);
    let part = tree.part(inner);
    tree.part(inner);
    tree.child("Highlight", outer);
    let middle = tree.child("Highlight", inner);
    tree.child("Highlight", part);
    assert_eq!(tree.marked(), [vec![0], vec![2], vec![1]]);
    let inside: Vec<_> = tree.read().1.iter().map(|h| h.inside).collect();
    assert_eq!(inside, [None, Some(0), Some(1)]);
    // Switched off, it leaves its parts to the one round it.
    tree.set(middle, "Enabled", Value::Bool(false));
    assert_eq!(tree.marked(), [vec![0, 2], vec![1]]);
}

#[test]
fn of_two_on_one_part_the_last_made_shows() {
    let mut tree = Tree::new();
    let part = tree.part(tree.workspace);
    tree.child("Highlight", part);
    tree.child("Highlight", part);
    assert_eq!(tree.marked(), [vec![], vec![0]]);
}

#[test]
fn no_more_show_than_the_limit_and_those_switched_off_count() {
    let mut tree = Tree::new();
    let mut made = Vec::new();
    for _ in 0..MOST_HIGHLIGHTS + 5 {
        let part = tree.part(tree.workspace);
        made.push(tree.child("Highlight", part));
    }
    assert_eq!(tree.read().1.len(), MOST_HIGHLIGHTS);
    assert_eq!(tree.marked().last(), Some(&vec![MOST_HIGHLIGHTS - 1]));
    tree.set(made[0], "Enabled", Value::Bool(false));
    assert_eq!(tree.read().1.len(), MOST_HIGHLIGHTS - 1);
    // One destroyed gives its place up.
    tree.model.destroy(made[0]).unwrap();
    assert_eq!(tree.marked().last(), Some(&vec![MOST_HIGHLIGHTS]));
}

#[test]
fn the_place_marks_what_each_station_says() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/places/07-highlight/Highlight.rbxlx"
    );
    let bytes = std::fs::read(path).unwrap();
    let classes = Rc::new(placewright_classdata::class_db());
    let model = placewright_place::load(&bytes, &classes).unwrap();
    let (blocks, highlights) = blocks_and_highlights(&model);

    // Every part a station's highlights mark, counted, with how many of them show.
    let of = |path: &str| {
        let mut at = model.service("Workspace").unwrap();
        for name in format!("Stations.{path}").split('.') {
            at = model.find_first_child(at, name).unwrap().unwrap();
        }
        let position = pad_position(&model, at);
        let near = |block: &usize| {
            let there = blocks[*block].transform.position;
            (there[0] - position[0]).abs() < 7.0 && (there[2] - position[2]).abs() < 12.0
        };
        let sets: Vec<BTreeSet<usize>> = highlights
            .iter()
            .map(|h| h.blocks.iter().copied().filter(near).collect())
            .filter(|set: &BTreeSet<usize>| !set.is_empty())
            .collect();
        sets.iter().map(BTreeSet::len).collect::<Vec<_>>()
    };
    for (station, wanted) in [
        ("Adornees.OnPart", vec![1]),
        ("Adornees.OnMeshPart", vec![1]),
        ("Adornees.OnModel", vec![7]),
        ("Adornees.OnSpecialMesh", vec![1]),
        ("Adornees.AdorneePart", vec![1]),
        ("Adornees.AdorneeModel", vec![7]),
        ("Adornees.NoAdornee", vec![]),
        ("Adornees.Shapes", vec![1; 5]),
        ("Depth.TopPart", vec![1]),
        ("Depth.OccludedModel", vec![7]),
        ("Depth.Off", vec![]),
        ("Together.CutOut", vec![1]),
        ("Together.Twice", vec![1]),
    ] {
        assert_eq!(of(station), wanted, "{station}");
    }
}

fn pad_position(model: &DataModel, station: InstanceId) -> [f32; 3] {
    let pad = model.find_first_child(station, "Pad").unwrap().unwrap();
    match model.get(pad, "CFrame").unwrap() {
        Value::CFrame(at) => at.position,
        other => panic!("{other:?}"),
    }
}
