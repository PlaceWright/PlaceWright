//! The meshes of the meshes place, where their files are: they are not in the repo, so
//! without them these tests pass over.

use std::path::Path;

use placewright_mesh::read;

fn files() -> Vec<(String, Vec<u8>)> {
    let folder =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/places/05-meshes/assets");
    let Ok(folder) = std::fs::read_dir(folder) else {
        println!("SKIPPED: the meshes place's assets are not on this machine");
        return Vec::new();
    };
    folder
        .flatten()
        .map(|file| file.path())
        .filter(|path| path.extension().is_some_and(|e| e == "mesh"))
        .map(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            (name.into_owned(), std::fs::read(&path).unwrap())
        })
        .collect()
}

#[test]
fn every_mesh_of_the_place_reads() {
    for (name, bytes) in files() {
        let mesh = read(&bytes).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(!mesh.triangles.is_empty(), "{name}");
        // Each is made about its middle.
        let (low, high) = mesh.bounds();
        for axis in 0..3 {
            let size = high[axis] - low[axis];
            assert!(
                (low[axis] + high[axis]).abs() < 0.001 * size.max(1.0),
                "{name}"
            );
        }
        // Leaves have normals of their own making, so only their length is sure.
        assert!(
            mesh.vertices.iter().all(|v| {
                let length = v.normal.iter().map(|n| n * n).sum::<f32>().sqrt();
                (length - 1.0).abs() < 1e-3 && v.uv.iter().all(|n| n.abs() < 100.0)
            }),
            "{name}"
        );
        assert!(mesh.weights.is_empty() || mesh.weights.len() == mesh.vertices.len());
    }
}

#[test]
fn a_mesh_cut_short_or_changed_is_an_error_and_no_panic() {
    for (name, bytes) in files() {
        if bytes.len() > 100_000 {
            continue;
        }
        for cut in (0..bytes.len()).step_by(bytes.len() / 40 + 1) {
            // Version 7 is chunks with no count, so one cut between two of them reads.
            let read = read(&bytes[..cut]);
            assert!(
                read.is_err() || bytes.starts_with(b"version 7"),
                "{name} cut to {cut}"
            );
        }
        let mut seed = 7u32;
        for _ in 0..60 {
            let mut changed = bytes.clone();
            for _ in 0..4 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = (seed >> 8) as usize % changed.len();
                changed[at] = seed as u8;
            }
            let _ = read(&changed);
        }
    }
}
