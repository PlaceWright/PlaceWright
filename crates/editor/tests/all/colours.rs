//! That no colour is named in the editor's code: each is a theme's, by its use.

use std::fs;
use std::path::{Path, PathBuf};

/// What is a colour though no theme names it, each with why.
const ALLOWED: &[(&str, &str, &str)] = &[
    (
        "theme.rs",
        "Color32::from_rgb(b, c, d)",
        "reads a theme's file",
    ),
    (
        "theme.rs",
        "Color32::from_rgba_unmultiplied(a, b, c, d)",
        "reads a theme's file",
    ),
    (
        "theme.rs",
        "is to be a colour, such as",
        "an example in words",
    ),
    (
        "screens/world.rs",
        "const AS_IT_IS: Color32 = Color32::WHITE;",
        "no tint on the world's picture",
    ),
    (
        "built_in/assets.rs",
        "const AS_IT_IS: Color32 = Color32::WHITE;",
        "no tint on an asset's picture",
    ),
];

fn sources(folder: &Path, all: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, all);
        } else {
            all.push(path);
        }
    }
}

/// Whether a line makes or names a colour: a constant or a constructor of `egui`'s types, or
/// one written out in hexadecimal.
fn names_a_colour(line: &str) -> bool {
    let after = |ty: &str| {
        let mut rest = line.split(ty).skip(1);
        rest.any(|rest| {
            let constant = rest.starts_with(|c: char| c.is_ascii_uppercase());
            (constant && !rest.starts_with("TRANSPARENT"))
                || rest.starts_with("from_")
                || rest.starts_with("new")
        })
    };
    let hex = line.split('#').skip(1).any(|rest| {
        let digits = rest.bytes().take_while(u8::is_ascii_hexdigit).count();
        [3, 4, 6, 8].contains(&digits) && line.contains('"')
    });
    after("Color32::") || after("Rgba::") || after("Hsva::") || hex || line.contains("hex_color!")
}

#[test]
fn no_colour_is_named_outside_the_theme_files() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut all = Vec::new();
    sources(&source, &mut all);
    assert!(all.len() > 20);
    let mut wrong = Vec::new();
    let mut used = vec![false; ALLOWED.len()];
    for path in &all {
        let name = path.strip_prefix(&source).unwrap().to_string_lossy();
        let name = name.replace('\\', "/");
        let text = fs::read_to_string(path).unwrap();
        let code = text.split("\n#[cfg(test)]").next().unwrap();
        for (n, line) in code.lines().enumerate() {
            let line = line.trim();
            if line.starts_with("//") || !names_a_colour(line) {
                continue;
            }
            let allowed =
                |(file, part, _): &(&str, &str, &str)| *file == name && line.contains(part);
            match ALLOWED.iter().position(allowed) {
                Some(at) => used[at] = true,
                None => wrong.push(format!("{name}:{}: {line}", n + 1)),
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "take these from the theme:\n{}",
        wrong.join("\n")
    );
    assert!(
        used.iter().all(|used| *used),
        "{used:?}: an allowance is not needed"
    );
}
