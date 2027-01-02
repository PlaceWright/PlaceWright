//! Times a large place as a place file and as folders with more and fewer parts in each
//! file: opening it, saving one moved part, and reading one changed file again.
//!
//! `cargo run --profile dist -p placewright-project --example measure -- <an empty folder>`,
//! and a number of parts to change it from 50,000. It makes the world itself, and takes
//! what it made away.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // Timing needs a clock.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use placewright_classdata::{class_db, names};
use placewright_core::ClassDb;
use placewright_place::{write_dom, Format};
use placewright_project::{open, read, Changes, Folder, Options};
use rbx_dom_weak::{InstanceBuilder, WeakDom};
use rbx_types::{CFrame, Color3uint8, Enum, Matrix3, Variant, Vector3};

/// How many parts each file has, in the folders.
const IN_A_FILE: [usize; 6] = [10, 100, 1_000, 3_000, 10_000, 50_000];

/// How often each thing is timed. Run it more than once: other work on the computer shows.
const TIMES: usize = 3;

/// The most models in one `Folder`, which more than 200 would make one file.
const IN_A_FOLDER: usize = 100;

/// A frame turned about the vertical, different for every number.
fn frame(number: usize) -> Variant {
    let (sin, cos) = (number as f32 * 0.37).sin_cos();
    let at = |n: usize| n as f32 * 4.1 + 0.25;
    CFrame::new(
        Vector3::new(at(number % 250), at(number % 7), at(number / 250)),
        Matrix3::new(
            Vector3::new(cos, 0.0, sin),
            Vector3::new(0.0, 1.0, 0.0),
            Vector3::new(-sin, 0.0, cos),
        ),
    )
    .into()
}

/// A part with every property stated, as Studio saves one.
fn part(number: usize, defaults: &[(&'static str, Variant)]) -> InstanceBuilder {
    let byte = |n: usize| (n % 256) as u8;
    InstanceBuilder::new("Part")
        .with_name(format!("Part{}", number % 50))
        .with_properties(defaults.iter().cloned())
        .with_properties([
            ("Anchored", true.into()),
            ("CFrame", frame(number)),
            (
                "Color",
                Color3uint8::new(byte(number), byte(number / 3), 90).into(),
            ),
            (
                "Material",
                Variant::Enum(Enum::from_u32([256, 272, 512, 816][number % 4])),
            ),
            (
                "Size",
                Vector3::new(1.0 + (number % 9) as f32 * 0.5, 1.2, 4.0).into(),
            ),
        ])
}

/// The world: models of so many parts, in folders, in Workspace.
fn world(parts: usize, in_a_file: usize) -> WeakDom {
    let database = names::database();
    let part_class = &database.classes["Part"];
    let chain = database.superclasses(part_class).unwrap();
    let stated = chain.iter().flat_map(|class| &class.default_properties);
    let defaults: Vec<(&'static str, Variant)> = stated
        .filter(|(name, _)| names::is_saved("Part", name))
        .filter(|(name, _)| !["Name", "Parent", "UniqueId", "HistoryId"].contains(name))
        .map(|(name, value)| (*name, value.clone()))
        .collect();
    let numbers: Vec<usize> = (0..parts).collect();
    let models = numbers.chunks(in_a_file).enumerate().map(|(at, numbers)| {
        InstanceBuilder::new("Model")
            .with_name(format!("Model{at}"))
            .with_children(numbers.iter().map(|number| part(*number, &defaults)))
    });
    let models: Vec<InstanceBuilder> = models.collect();
    let mut models = models.into_iter().peekable();
    let mut workspace = InstanceBuilder::new("Workspace").with_name("Workspace");
    let mut area = 0;
    while models.peek().is_some() {
        workspace = workspace.with_child(
            InstanceBuilder::new("Folder")
                .with_name(format!("Area{area}"))
                .with_children(models.by_ref().take(IN_A_FOLDER)),
        );
        area += 1;
    }
    WeakDom::new(InstanceBuilder::new("DataModel").with_child(workspace))
}

/// The middle time, and the shortest and longest.
fn told(mut times: Vec<f64>) -> String {
    times.sort_by(f64::total_cmp);
    format!(
        "{:>7.1} ({:.1} to {:.1})",
        times[times.len() / 2],
        times[0],
        times[times.len() - 1]
    )
}

fn since(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

/// Does it several times, and gives how long it took.
fn timed(mut work: impl FnMut(usize)) -> String {
    let times = (0..TIMES).map(|round| {
        let start = Instant::now();
        work(round);
        since(start)
    });
    told(times.collect())
}

fn megabytes(bytes: u64) -> String {
    format!("{:.2} MB", bytes as f64 / 1e6)
}

fn place_file(to: &Path, parts: usize, format: Format, classes: &Rc<ClassDb>) {
    let dom = world(parts, 100);
    let save = || {
        let bytes = write_dom(&dom, dom.root().children(), format).unwrap();
        let beside = to.with_extension("writing");
        fs::write(&beside, &bytes).unwrap();
        fs::File::options()
            .write(true)
            .open(&beside)
            .unwrap()
            .sync_all()
            .unwrap();
        fs::rename(&beside, to).unwrap();
    };
    save();
    println!("{format:?}: {}", megabytes(fs::metadata(to).unwrap().len()));
    println!(
        "  open               {}",
        timed(|_| drop(open(to, classes).unwrap()))
    );
    println!("  save one change    {}", timed(|_| save()));
}

/// Every file under a folder.
fn files(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.push(path);
        }
    }
    found
}

fn folder(to: &Path, parts: usize, in_a_file: usize, classes: &Rc<ClassDb>) {
    let options = Options {
        name: "Large".to_owned(),
        ..Options::default()
    };
    let start = Instant::now();
    let folder = Folder::of_place(world(parts, in_a_file), classes, &options);
    folder.write(to, false).unwrap();
    let wrote = start.elapsed().as_secs_f64();
    let all = files(to);
    let sizes: Vec<u64> = all
        .iter()
        .map(|it| fs::metadata(it).unwrap().len())
        .collect();
    let model = to.join("world/Workspace/Area0/Model0.model.json");
    println!(
        "{} parts in a file: {} files, {}, {} each; written in {wrote:.1} s",
        in_a_file.min(parts),
        all.len(),
        megabytes(sizes.iter().sum()),
        megabytes(fs::metadata(&model).unwrap().len()),
    );
    let (mut whole, mut of_files) = (Vec::new(), Vec::new());
    for _ in 0..TIMES {
        let start = Instant::now();
        let project = read(to).unwrap();
        of_files.push(since(start));
        let place = project.into_place(classes).unwrap();
        whole.push(since(start));
        drop(place);
    }
    println!("  open               {}", told(whole));
    println!("    of it, the files {}", told(of_files));

    let opened = open(to, classes).unwrap();
    let mut at = opened.model.service("Workspace").unwrap();
    // To a part in the middle of the first model.
    for (depth, _) in ["Area0", "Model0", "Part"].iter().enumerate() {
        let children = opened.model.children(at).unwrap();
        at = children[if depth == 2 { children.len() / 2 } else { 0 }];
    }
    let source = &opened.sources[&at];
    let save = timed(|round| {
        let mut changes = Changes::new(classes);
        changes
            .set(source, "Part", "CFrame", &frame(round + 7))
            .unwrap();
        changes.write().unwrap();
    });
    println!("  save one change    {save}");

    // The one file, as a project of its own.
    let alone = to.join("one.project.json");
    let path = model.strip_prefix(to).unwrap().to_string_lossy();
    let path = path.replace('\\', "/");
    let text = format!(r#"{{ "name": "one", "tree": {{ "$path": "{path}" }} }}"#);
    fs::write(&alone, text).unwrap();
    let again = timed(|_| {
        drop(read(&alone).unwrap().into_model(classes).unwrap());
    });
    println!("  read a changed file{again}");
}

fn main() {
    let mut args = std::env::args().skip(1);
    let to = PathBuf::from(args.next().expect("give an empty folder to work in"));
    let parts = args.next().map_or(50_000, |count| count.parse().unwrap());
    fs::create_dir_all(&to).unwrap();
    assert!(
        fs::read_dir(&to).unwrap().next().is_none(),
        "the folder must be empty"
    );
    let classes = Rc::new(class_db());
    let start = Instant::now();
    println!("{parts} parts. Milliseconds: the middle of {TIMES}, and the least and most");
    place_file(&to.join("large.rbxlx"), parts, Format::Xml, &classes);
    place_file(&to.join("large.rbxl"), parts, Format::Binary, &classes);
    for in_a_file in IN_A_FILE {
        folder(&to.join(in_a_file.to_string()), parts, in_a_file, &classes);
    }
    fs::remove_dir_all(&to).unwrap();
    println!("in all {:.0} s", start.elapsed().as_secs_f64());
}
