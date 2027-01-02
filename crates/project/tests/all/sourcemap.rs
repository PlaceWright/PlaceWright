//! The source map, against those Rojo makes of the samples, which are kept beside them. To
//! make one again: `rojo sourcemap fixtures/projects/<name> --include-non-scripts
//! -o fixtures/projects/<name>.sourcemap.json`.

use std::fs;

use placewright_project::{alone, sourcemap, Alone};
use placewright_testkit::places::classes;
use placewright_testkit::text::differences;
use serde_json::Value;

use crate::samples::{fixtures, SAMPLES};

/// A map as a line for each instance: where it is, its class and its files.
fn lines(map: &str) -> Vec<String> {
    let map: Value = serde_json::from_str(map).unwrap();
    let mut lines = Vec::new();
    let mut left = vec![(&map, String::new())];
    while let Some((at, above)) = left.pop() {
        let name = format!("{above}/{}", at["name"].as_str().unwrap());
        let files = at["filePaths"].as_array();
        let files: Vec<&str> = files
            .into_iter()
            .flatten()
            .flat_map(Value::as_str)
            .collect();
        lines.push(format!("{name} {} {}", at["className"], files.join(" ")));
        let children = at["children"].as_array().into_iter().flatten().rev();
        left.extend(children.map(|child| (child, name.clone())));
    }
    lines
}

fn map_of(place: &Alone, everything: bool) -> String {
    let opened = place.open(&classes()).unwrap_or_else(|why| panic!("{why}"));
    let folder = place.place.canonicalize().unwrap();
    // As the reader's own paths are, with nothing before the drive.
    let folder = placewright_project::whole(&folder);
    sourcemap(&opened, place, &folder, everything)
}

/// Where Rojo's map is not of the place that Rojo builds, as ours is: what is in the map, and
/// what is in the place. It gives a name that a meta file changes as it was, names an init file
/// that is not used, and has files that a pattern leaves out.
const OTHERWISE: [(&str, Option<&str>); 7] = [
    (
        "/Renamed \"StringValue\"",
        Some("/Called so \"StringValue\""),
    ),
    (" server/Package/init.server.luau", Some("")),
    ("/Shared/Direct.spec ", None),
    ("/ServerStorage/Direct.spec ", None),
    ("/Util.spec ", None),
    ("/Deeper.spec ", None),
    ("/skip", None),
];

fn as_built(line: &str) -> Option<String> {
    let other = OTHERWISE.iter().find(|(has, _)| line.contains(has));
    let Some((has, built)) = other else {
        return Some(line.to_owned());
    };
    built.map(|built| line.replace(has, built))
}

#[test]
fn a_samples_map_is_the_one_rojo_makes() {
    let mut found = Vec::new();
    for (name, within) in SAMPLES {
        let of_rojo = fixtures().join(format!("{name}.sourcemap.json"));
        let mut of_rojo = lines(&fs::read_to_string(of_rojo).unwrap());
        let mut ours = lines(&map_of(&alone(&fixtures().join(name).join(within)), true));
        // The place itself is called here what it is played as.
        for map in [&mut of_rojo, &mut ours] {
            let top = map[0].split(' ').next().unwrap().to_owned();
            for line in map.iter_mut() {
                *line = line.replacen(&top, "", 1);
            }
        }
        let of_rojo: Vec<String> = of_rojo.iter().flat_map(|it| as_built(it)).collect();
        for line in differences(&of_rojo, &ours) {
            found.push(format!("{name}: {line}"));
        }
    }
    assert!(found.is_empty(), "Rojo's is left\n{}", found.join("\n"));
}

#[test]
fn a_map_of_scripts_has_them_and_what_they_are_in() {
    let place = alone(&fixtures().join("code-only"));
    let map: Value = serde_json::from_str(&map_of(&place, false)).unwrap();
    let names = |at: &Value| -> Vec<String> {
        let children = at["children"].as_array().into_iter().flatten();
        let names = children.map(|child| child["name"].as_str().unwrap().to_owned());
        names.collect()
    };
    assert_eq!(names(&map), ["ReplicatedStorage", "ServerScriptService"]);
    let main = &map["children"][1]["children"][0]["children"][0];
    assert_eq!(main["filePaths"][0], "src/server/Main.server.luau");
}

#[test]
fn what_the_worlds_place_file_holds_is_in_the_map() {
    let map = map_of(&alone(&fixtures().join("code-only")), true);
    let lines = lines(&map);
    let has = |line: &str| lines.iter().any(|it| it == line);
    assert!(
        has("/code-only/Workspace/Baseplate/Texture \"Texture\" "),
        "{lines:#?}"
    );
}
