//! Every version of the file, from tiny meshes written here byte by byte.

use placewright_mesh::{read, Frame, Mesh, MeshError, Pose};

/// A triangle in the plane z = 0, facing +Z.
const CORNERS: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 4.0, 0.0]];
const UVS: [[f32; 2]; 3] = [[0.0, 1.0], [1.0, 1.0], [0.0, 0.0]];

#[derive(Default)]
struct File(Vec<u8>);

impl File {
    fn version(version: &str) -> File {
        File(format!("version {version}\n").into_bytes())
    }
    fn bytes(mut self, bytes: &[u8]) -> File {
        self.0.extend_from_slice(bytes);
        self
    }
    fn u16s(self, numbers: &[u16]) -> File {
        numbers.iter().fold(self, |f, n| f.bytes(&n.to_le_bytes()))
    }
    fn u32s(self, numbers: &[u32]) -> File {
        numbers.iter().fold(self, |f, n| f.bytes(&n.to_le_bytes()))
    }
    fn floats(self, numbers: &[f32]) -> File {
        numbers.iter().fold(self, |f, n| f.bytes(&n.to_le_bytes()))
    }
    /// The three corners, `size` bytes each.
    fn corners(mut self, size: usize) -> File {
        for (corner, uv) in CORNERS.iter().zip(&UVS) {
            self = self.floats(corner).floats(&[0.0, 0.0, 1.0]).floats(uv);
            self = self.bytes(&[0; 4]);
            if size == 40 {
                self = self.bytes(&[10, 20, 30, 40]);
            }
        }
        self
    }
    /// A named chunk of versions 6 and 7.
    fn chunk(self, name: &[u8; 8], version: u32, body: File) -> File {
        self.bytes(name)
            .u32s(&[version, body.0.len() as u32])
            .bytes(&body.0)
    }
}

fn check(mesh: &Mesh, color: [u8; 4]) {
    assert_eq!(mesh.triangles, [[0, 1, 2]]);
    assert_eq!(mesh.vertices.len(), 3);
    for (vertex, (corner, uv)) in mesh.vertices.iter().zip(CORNERS.iter().zip(&UVS)) {
        assert_eq!(vertex.position, *corner);
        assert_eq!(vertex.normal, [0.0, 0.0, 1.0]);
        assert_eq!(vertex.uv, *uv);
        assert_eq!(vertex.color, color);
    }
    assert_eq!(mesh.bounds(), ([0.0; 3], [2.0, 4.0, 0.0]));
}

fn version_1(version: &str, scale: f32) -> Vec<u8> {
    let mut text = format!("version {version}\n1\n");
    for (c, uv) in CORNERS.iter().zip(&UVS) {
        let [x, y, z] = c.map(|n| n * scale);
        let (u, v) = (uv[0], 1.0 - uv[1]);
        text += &format!("[{x},{y},{z}][0,0,1][{u},{v},0]");
    }
    text.into_bytes()
}

fn version_2(size: u8) -> Vec<u8> {
    let file = File::version("2.00").u16s(&[12]).bytes(&[size, 12]);
    let file = file.u32s(&[3, 1]).corners(size.into());
    file.u32s(&[0, 1, 2]).0
}

/// Two levels of detail: the second is the triangle turned over.
fn version_3() -> Vec<u8> {
    let file = File::version("3.00").u16s(&[16]).bytes(&[40, 12]);
    let file = file.u16s(&[4, 3]).u32s(&[3, 2]).corners(40);
    file.u32s(&[0, 1, 2, 2, 1, 0]).u32s(&[0, 1, 2]).0
}

/// Two bones, "low" at the origin and "high" 2 studs over it, and the bytes of a skin
/// in which the last corner hangs from the second and the others from the first.
struct Rig;

impl Rig {
    const NAMES: &'static [u8] = b"low\0high\0";

    fn influences(file: File) -> File {
        let first = [0, 0, 0, 0, 255, 0, 0, 0];
        file.bytes(&first)
            .bytes(&first)
            .bytes(&[1, 0, 0, 0, 255, 0, 0, 0])
    }
    fn bones(file: File, parents: [u16; 2]) -> File {
        let turn = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        let file = file.u32s(&[0]).u16s(&[parents[0], 0xffff]).floats(&[0.0]);
        let file = file.floats(&turn).floats(&[0.0, 0.0, 0.0]);
        let file = file.u32s(&[4]).u16s(&[parents[1], 0xffff]).floats(&[0.0]);
        file.floats(&turn).floats(&[0.0, 2.0, 0.0])
    }
    fn subsets(file: File, vertices: u32) -> File {
        let mut named = [0xffff; 26];
        named[..2].copy_from_slice(&[0, 1]);
        file.u32s(&[0, 1, 0, vertices, 2]).u16s(&named)
    }
}

fn version_4(parents: [u16; 2], subset: u32) -> Vec<u8> {
    let file = File::version("4.01").u16s(&[24, 0]).u32s(&[3, 1]);
    let file = file.u16s(&[2, 2]).u32s(&[Rig::NAMES.len() as u32]);
    let file = file.u16s(&[1]).bytes(&[1, 0]).corners(40);
    let file = Rig::influences(file).u32s(&[0, 1, 2]).u32s(&[0, 1]);
    Rig::subsets(Rig::bones(file, parents).bytes(Rig::NAMES), subset).0
}

fn version_6() -> Vec<u8> {
    let core = File::default().u32s(&[3]).corners(40);
    let core = core.u32s(&[2, 0, 1, 2, 2, 1, 0]);
    let levels = File::default().u16s(&[0]).bytes(&[1]).u32s(&[3, 0, 1, 2]);
    let skin = Rig::influences(File::default().u32s(&[3])).u32s(&[2]);
    let skin = Rig::bones(skin, [0xffff, 0]);
    let skin = skin.u32s(&[Rig::NAMES.len() as u32]).bytes(Rig::NAMES);
    let skin = Rig::subsets(skin.u32s(&[1]), 3);
    File::version("6.00")
        .chunk(b"NOTKNOWN", 9, File::default().u32s(&[7]))
        .chunk(b"COREMESH", 1, core)
        .chunk(b"LODS\0\0\0\0", 1, levels)
        .chunk(b"SKINNING", 1, skin)
        .0
}

/// The start of a Draco part of plain triangles, up to its attributes.
fn draco(faces: u8, points: u8) -> File {
    let file = File::default().bytes(b"DRACO").bytes(&[2, 2, 1, 0, 0, 0]);
    file.bytes(&[faces, points, 1, 0, 1, 2])
}

fn version_7(draco: File) -> Vec<u8> {
    let core = File::default()
        .u32s(&[draco.0.len() as u32])
        .bytes(&draco.0);
    File::version("7.00").chunk(b"COREMESH", 2, core).0
}

/// Positions quantized to two bits, normals and image coordinates plain, colours as
/// bytes, each as one of Draco's ways of storing.
fn compressed() -> File {
    const PLAIN: u8 = 0;
    const QUANTIZED: u8 = 2;
    let file = draco(1, 3).bytes(&[1, 4]);
    let file = file.bytes(&[0, 9, 3, 0, 0]).bytes(&[1, 9, 3, 0, 1]);
    let file = file.bytes(&[3, 9, 2, 0, 2]).bytes(&[2, 2, 4, 1, 4]);
    let mut file = file.bytes(&[QUANTIZED, PLAIN, PLAIN, PLAIN]);
    // Differences from the point before, the sign in the lowest bit, one byte each:
    // (0,0,0), (+2,0,0) and (-2,+3,0). The step is 4/3.
    file = file.bytes(&[0, 1, 0, 1]);
    file = file.bytes(&[0, 0, 0, 4, 0, 0, 3, 6, 0]).u32s(&[0, 3]);
    file = (0..3).fold(file, |f, _| f.floats(&[0.0, 0.0, 1.0]));
    file = UVS.iter().fold(file, |f, uv| f.floats(uv));
    file = (0..3).fold(file, |f, _| f.bytes(&[10, 20, 30, 40]));
    file.floats(&[0.0, 0.0, 0.0, 4.0]).bytes(&[2])
}

#[test]
fn text_versions_read_at_their_own_scales() {
    check(&read(&version_1("1.00", 2.0)).unwrap(), [255; 4]);
    check(&read(&version_1("1.01", 1.0)).unwrap(), [255; 4]);
}

#[test]
fn version_2_reads_with_and_without_colours() {
    check(&read(&version_2(36)).unwrap(), [255; 4]);
    check(&read(&version_2(40)).unwrap(), [10, 20, 30, 40]);
}

#[test]
fn the_lesser_levels_of_detail_are_kept_apart() {
    for file in [version_3(), version_6()] {
        let mesh = read(&file).unwrap();
        check(&mesh, [10, 20, 30, 40]);
        assert_eq!(mesh.lesser, [vec![[2, 1, 0]]]);
    }
    assert!(read(&version_2(40)).unwrap().lesser.is_empty());
}

#[test]
fn a_draco_part_reads() {
    let mesh = read(&version_7(compressed())).unwrap();
    assert_eq!(mesh.triangles, [[0, 1, 2]]);
    let step = 4.0 / 3.0;
    let positions: Vec<_> = mesh.vertices.iter().map(|v| v.position).collect();
    let expected = [[0.0; 3], [2.0 * step, 0.0, 0.0], [0.0, 4.0, 0.0]];
    for (a, b) in positions.iter().flatten().zip(expected.iter().flatten()) {
        assert!((a - b).abs() < 1e-5, "{positions:?}");
    }
    assert!(mesh.vertices.iter().zip(&UVS).all(|(v, uv)| v.uv == *uv));
    assert_eq!(mesh.vertices[2].normal, [0.0, 0.0, 1.0]);
    assert_eq!(mesh.vertices[2].color, [10, 20, 30, 40]);
}

#[test]
fn a_skeleton_reads_and_bends_the_mesh() {
    for file in [version_4([0xffff, 0], 3), version_6()] {
        let mesh = read(&file).unwrap();
        check(&mesh, [10, 20, 30, 40]);
        let bones: Vec<_> = mesh.bones.iter().map(|b| (&*b.name, b.parent)).collect();
        assert_eq!(bones, [("low", None), ("high", Some(0))]);
        assert_eq!(mesh.weights[0][0], (0, 1.0));
        assert_eq!(mesh.weights[2][0], (1, 1.0));

        let still = |name: &str, y: f32| {
            let position = [0.0, y, 0.0];
            let frame = Frame {
                position,
                ..Frame::IDENTITY
            };
            (name.into(), frame)
        };
        let rest = Pose {
            bones: vec![still("low", 0.0), still("high", 2.0)],
            scale: [1.0; 3],
            ..Pose::default()
        };
        assert_eq!(mesh.posed(&rest).vertices, mesh.vertices);

        // "high" turned a quarter about Z: what was 2 above it is now 2 to its left.
        let mut bent = rest.clone();
        bent.bones[1].1.rotation = [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let bent = mesh.posed(&bent);
        assert_eq!(bent.vertices[2].position, [-2.0, 2.0, 0.0]);
        assert_eq!(bent.vertices[1].position, CORNERS[1]);

        // A part twice the mesh's size has its bones twice as far out.
        let twice = Pose {
            bones: vec![still("low", 0.0), still("high", 4.0)],
            scale: [2.0; 3],
            ..Pose::default()
        };
        assert_eq!(mesh.posed(&twice).vertices, mesh.vertices);

        // A bone with no name in the pose goes with its parent.
        let moved = Pose {
            bones: vec![still("low", 5.0)],
            scale: [1.0; 3],
            ..Pose::default()
        };
        assert_eq!(mesh.posed(&moved).vertices[2].position, [0.0, 9.0, 0.0]);
    }
}

#[test]
fn what_is_no_mesh_or_of_no_known_version_says_so() {
    assert_eq!(read(b""), Err(MeshError::NotAMesh));
    assert_eq!(read(b"<html>\n"), Err(MeshError::NotAMesh));
    assert!(matches!(
        read(b"version 8.00\nabc"),
        Err(MeshError::Unknown(_))
    ));
    let mut edge_breaker = compressed();
    edge_breaker.0[8] = 1;
    assert!(matches!(
        read(&version_7(edge_breaker)),
        Err(MeshError::Unknown(_))
    ));
}

#[test]
fn damaged_files_are_refused() {
    let damaged = |file: Vec<u8>| assert!(matches!(read(&file), Err(MeshError::Damaged(_))));
    // A triangle with a corner there is not.
    let mut file = version_2(40);
    let last = file.len() - 4;
    file[last] = 3;
    damaged(file);
    // A place that is no number.
    let mut file = version_2(40);
    file[25..29].copy_from_slice(&f32::NAN.to_le_bytes());
    damaged(file);
    // A bone that hangs from itself, one from a later one, and too long a subset.
    damaged(version_4([0xffff, 1], 3));
    damaged(version_4([1, 0xffff], 3));
    damaged(version_4([0xffff, 0], 4));
}

#[test]
fn a_file_cut_short_or_with_any_byte_changed_never_panics() {
    let files = [
        version_1("1.00", 2.0),
        version_2(40),
        version_3(),
        version_4([0xffff, 0], 3),
        version_6(),
        version_7(compressed()),
    ];
    for file in files {
        read(&file).unwrap();
        for end in 0..file.len() {
            let _ = read(&file[..end]);
        }
        for at in 0..file.len() {
            for value in [0, 1, 0x7f, 0x80, 0xff] {
                let mut changed = file.clone();
                changed[at] = value;
                let _ = read(&changed);
            }
        }
    }
}

#[test]
fn huge_counts_are_refused_before_anything_is_made_for_them() {
    let file = File::version("2.00").u16s(&[12]).bytes(&[40, 12]);
    assert!(read(&file.u32s(&[u32::MAX, u32::MAX]).0).is_err());
    let file = File::version("2.00").u16s(&[12]).bytes(&[40, 12]);
    assert_eq!(read(&file.u32s(&[3_000_000, 1]).0), Err(MeshError::Short));
    assert!(read(b"version 1.00\n99999999999\n[0,0,0]").is_err());
    // More attributes than a mesh has.
    let many = draco(1, 3).bytes(&[1, 100]).bytes(&[0; 600]);
    assert!(matches!(read(&version_7(many)), Err(MeshError::Unknown(_))));
}
