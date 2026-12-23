//! A mesh whose shape shows whether a part collides as it.

use std::fmt::Write;

use placewright_pack::{Kind, Loader, Location, MemoryFetch, PackBuilder, Side, Sides};

/// A trough four studs each way, open at the top: two walls a stud thick along Z and a
/// floor between them, as a mesh file.
pub fn trough() -> Vec<u8> {
    let outline = [
        [-2.0, -2.0],
        [2.0, -2.0],
        [2.0, 2.0],
        [1.0, 2.0],
        [1.0, -1.0],
        [-1.0, -1.0],
        [-1.0, 2.0],
        [-2.0, 2.0],
    ];
    let mut faces: Vec<[[f64; 3]; 3]> = Vec::new();
    for (n, [ax, ay]) in outline.iter().enumerate() {
        let [bx, by] = outline[(n + 1) % outline.len()];
        let [a, b] = [[*ax, *ay, 2.0], [bx, by, 2.0]];
        let [c, d] = [[bx, by, -2.0], [*ax, *ay, -2.0]];
        faces.extend([[a, d, c], [a, c, b]]);
    }
    for [a, b, c] in [
        [0, 1, 4],
        [0, 4, 5],
        [1, 2, 3],
        [1, 3, 4],
        [0, 5, 6],
        [0, 6, 7],
    ] {
        let at = |n: usize, z: f64| [outline[n][0], outline[n][1], z];
        faces.push([at(a, 2.0), at(b, 2.0), at(c, 2.0)]);
        faces.push([at(a, -2.0), at(c, -2.0), at(b, -2.0)]);
    }
    let mut text = format!("version 1.01\n{}\n", faces.len());
    for [x, y, z] in faces.iter().flatten() {
        write!(text, "[{x},{y},{z}][0,1,0][0,0,0]").unwrap();
    }
    text.into_bytes()
}

/// A loader over one side's pack, which holds the trough as `rbxassetid://1`.
///
/// # Panics
/// If the pack cannot be made.
pub fn troughs(side: Side) -> Loader {
    let mut pack = PackBuilder::new();
    pack.add("mesh", Kind::Mesh, trough());
    pack.alias("rbxassetid://1", "mesh");
    let pack = pack.build("test", Sides::BOTH).unwrap().subset(side);
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("pack", pack.folder());
    Loader::new(Box::new(fetch), Location::Folder("pack".to_owned()))
}
