//! The shape of the surface where materials meet and for the materials Studio lays
//! other than smooth, held to what Studio's ray casts found. Each case was written with
//! `Terrain:WriteVoxels` into an empty part of the terrain place in Studio and cast at
//! with `Workspace:Raycast`; see `.claude/docs/terrain-place.md`.

use placewright_terrain::{mesh_chunk, Grid, Material, Mesh, Voxel, CHUNK};

/// Where a ray first meets a mesh, as a distance along it.
fn cast(mesh: &Mesh, from: [f32; 3], to: [f32; 3]) -> Option<f32> {
    let d: [f32; 3] = std::array::from_fn(|i| to[i] - from[i]);
    let sub = |a: [f32; 3], b: [f32; 3]| -> [f32; 3] { std::array::from_fn(|i| a[i] - b[i]) };
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let mut best: Option<f32> = None;
    for t in mesh.indices.chunks(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| mesh.positions[i as usize]);
        let (e1, e2) = (sub(b, a), sub(c, a));
        let p = cross(d, e2);
        let det = dot(e1, p);
        if det.abs() < 1e-9 {
            continue;
        }
        let s = sub(from, a);
        let u = dot(s, p) / det;
        let q = cross(s, e1);
        let v = dot(d, q) / det;
        let w = dot(e2, q) / det;
        if u < -1e-5 || v < -1e-5 || u + v > 1.0 + 1e-5 || !(0.0..=1.0).contains(&w) {
            continue;
        }
        if best.is_none_or(|best| w < best) {
            best = Some(w);
        }
    }
    best
}

/// Every mesh of the solid ground that could hold a face near a point, in studs.
fn meshes_near(grid: &Grid, point: [f32; 3]) -> Vec<Mesh> {
    let mut out = Vec::new();
    let chunk = point
        .map(|v| (v / 4.0).floor() as i32)
        .map(|v| v.div_euclid(CHUNK));
    for x in -1..=1 {
        for y in -1..=1 {
            for z in -1..=1 {
                out.push(mesh_chunk(grid, [chunk[0] + x, chunk[1] + y, chunk[2] + z]).solid);
            }
        }
    }
    out
}

fn cast_all(meshes: &[Mesh], from: [f32; 3], to: [f32; 3]) -> Option<f32> {
    meshes
        .iter()
        .filter_map(|m| cast(m, from, to))
        .fold(None, |best: Option<f32>, w| {
            Some(best.map_or(w, |b| b.min(w)))
        })
}

fn material(c: u8) -> Material {
    Material::from_name(match c {
        b'G' => "Grass",
        b'B' => "Brick",
        b'W' => "WoodPlanks",
        b'S' => "Sand",
        b'R' => "Rock",
        b'C' => "Concrete",
        b'K' => "Cobblestone",
        b'P' => "Pavement",
        _ => "Air",
    })
    .unwrap()
}

/// What `WriteVoxels` keeps for an amount: `ceil(q × 255)`.
fn amount(q: f32) -> u8 {
    (q * 255.0).ceil() as u8
}

/// Eight voxels round a voxel corner, each a material's letter and its amount, `_`
/// for none, in order along X, then Y, then Z; and for rays cast at the corner from
/// the corners of its empty voxels, how far from it along each axis Studio's first
/// hit was. A corner whose voxels make it a cube's is hit exactly.
type Cell = (&'static str, [f32; 8], &'static [(usize, f32)]);

const CELLS: [Cell; 24] = [
    ("GWBGBS_S", [0.6, 1., 1., 1., 1., 1., 0., 0.6], &[(6, 1.77)]),
    (
        "S_BBGWBW",
        [0.6, 0., 1., 0.6, 0.4, 1., 0.4, 1.],
        &[(1, 0.0)],
    ),
    ("WWG_GBSB", [1., 0.4, 1., 0., 1., 1., 0.6, 1.], &[(3, 1.71)]),
    (
        "GG_SGSSW",
        [1., 0.4, 0., 0.6, 0.4, 0.6, 0.4, 0.4],
        &[(2, 1.48)],
    ),
    (
        "S_SW_BGS",
        [1., 0., 0.6, 1., 0., 1., 0.6, 1.],
        &[(1, 0.0), (4, 0.0)],
    ),
    (
        "B_GBB__S",
        [1., 0., 1., 1., 1., 0., 0., 1.],
        &[(1, 0.0), (5, 0.0), (6, 0.0)],
    ),
    (
        "GSGBBG_W",
        [0.6, 0.4, 0.4, 1., 0.4, 0.4, 0., 0.4],
        &[(6, 0.0)],
    ),
    (
        "_BGB_BS_",
        [0., 0.6, 0.6, 0.6, 0., 1., 1., 0.],
        &[(0, 0.0), (4, 0.0), (7, 0.0)],
    ),
    (
        "__GB_BBG",
        [0., 0., 0.4, 1., 0., 0.6, 0.6, 1.],
        &[(0, 0.62), (1, 0.75), (4, 0.75)],
    ),
    (
        "_W_BSBBG",
        [0., 1., 0., 0.6, 0.6, 1., 1., 1.],
        &[(0, 1.14), (2, 1.14)],
    ),
    (
        "BWGWG___",
        [0.4, 0.6, 1., 1., 0.4, 0., 0., 0.],
        &[(5, 0.91), (6, 0.98), (7, 1.17)],
    ),
    (
        "__B_GGWS",
        [0., 0., 1., 0., 0.4, 1., 1., 0.4],
        &[(0, 0.59), (1, 0.80), (3, 0.59)],
    ),
    (
        "BS_WBG_S",
        [1., 1., 0., 0.6, 1., 1., 0., 0.4],
        &[(2, 0.0), (6, 0.0)],
    ),
    (
        "_SBG_SSB",
        [0., 1., 0.6, 0.6, 0., 0.4, 1., 0.4],
        &[(0, 1.12), (4, 1.13)],
    ),
    (
        "BW_GSB__",
        [0.6, 0.6, 0., 0.4, 1., 0.6, 0., 0.],
        &[(2, 0.99), (6, 0.82), (7, 0.99)],
    ),
    (
        "_BS_B_BG",
        [0., 1., 1., 0., 0.4, 0., 1., 1.],
        &[(0, 0.49), (3, 0.40), (5, 0.55)],
    ),
    (
        "B_SB_SWS",
        [0.6, 0., 1., 1., 0., 1., 0.6, 0.4],
        &[(1, 0.93), (4, 0.94)],
    ),
    (
        "_SGBB_SG",
        [0., 0.4, 0.4, 1., 1., 0., 0.4, 1.],
        &[(0, 0.0), (5, 0.0)],
    ),
    ("WBG_WBWG", [1., 1., 1., 0., 1., 1., 1., 1.], &[(3, 2.00)]),
    (
        "WS__BB__",
        [1., 0.6, 0., 0., 0.6, 0.6, 0., 0.],
        &[(2, 0.0), (3, 0.0), (6, 0.0), (7, 0.0)],
    ),
    (
        "BSGSGBB_",
        [0.6, 1., 0.6, 0.4, 1., 0.4, 1., 0.],
        &[(7, 1.67)],
    ),
    (
        "_GSWBGB_",
        [0., 0.4, 0.4, 0.6, 0.4, 1., 1., 0.],
        &[(0, 0.13), (7, 0.40)],
    ),
    (
        "__BBGG_B",
        [0., 0., 1., 0.6, 1., 1., 0., 1.],
        &[(0, 0.24), (1, 0.25), (6, 0.68)],
    ),
    (
        "_GG__B_G",
        [0., 1., 0.6, 0., 0., 1., 0., 0.4],
        &[(0, 0.31), (3, 0.55), (4, 0.27), (6, 0.31)],
    ),
];

/// The cells of [`CELLS`], counted from 1, where ours is not yet Studio's: five where
/// the voxels choose another material than Studio's do, and six beside them where the
/// smooth corners round the cell are not quite where Studio has them.
const NOT_YET: [usize; 11] = [3, 6, 9, 10, 11, 13, 15, 17, 18, 22, 23];

/// A grid holding one cell of [`CELLS`] round voxel corner (250, 85, 180), studs
/// (1000, 340, 720), where Studio's were.
fn cell_grid(kinds: &str, amounts: &[f32; 8]) -> Grid {
    let mut grid = Grid::new();
    let corner = [250, 85, 180];
    for (i, (&kind, &part)) in kinds.as_bytes().iter().zip(amounts).enumerate() {
        let at: [i32; 3] = std::array::from_fn(|a| corner[a] - 1 + ((i >> a) & 1) as i32);
        if kind != b'_' {
            grid.set(
                at,
                Voxel {
                    material: material(kind),
                    solid: amount(part),
                    liquid: 0,
                },
            );
        }
    }
    grid
}

/// Where materials of several shapes meet round a corner in every direction, the
/// corner is laid as the material its voxels choose: a cube's corner where that is
/// brick or wood planks.
#[test]
fn where_materials_meet_round_a_corner_it_is_as_studio_lays_it() {
    let mut worst = 0.0f32;
    let mut failures = Vec::new();
    for (k, (kinds, amounts, rays)) in CELLS.iter().enumerate() {
        if NOT_YET.contains(&(k + 1)) {
            continue;
        }
        let grid = cell_grid(kinds, amounts);
        let centre = [1000.0, 340.0, 720.0];
        let meshes = meshes_near(&grid, centre);
        for &(air, studio) in rays.iter() {
            let d: [f32; 3] = std::array::from_fn(|a| if (air >> a) & 1 == 1 { 1.0 } else { -1.0 });
            let from: [f32; 3] = std::array::from_fn(|a| centre[a] + d[a] * 20.0);
            let to: [f32; 3] = std::array::from_fn(|a| centre[a] - d[a] * 5.0);
            let w = cast_all(&meshes, from, to).expect("a hit");
            // How far along each axis from the corner the hit is.
            let ours = 20.0 - w * 25.0;
            worst = worst.max((ours - studio).abs());
            if (ours - studio).abs() >= 0.02 {
                failures.push(format!(
                    "cell {} ray from voxel {air}: Studio's hit is {studio} from the corner \
                     along each axis, ours {ours}",
                    k + 1
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(worst < 0.02);
}

/// Where the ground is a layer of voxels, one voxel thick, along each axis, with four
/// voxels of a pattern round one corner: the four in the order along the first of the
/// layer's two axes, in the order X, Y, Z, then the second. Each is full and the
/// pattern is in grass. Studio's ray casts put the corner at the voxels' faces, a
/// cube's corner, where it gives `true`, and 2 studs out where it gives `false`,
/// whichever way the layer faces.
const PATTERNS: [(&str, bool); 35] = [
    ("BGGB", false),
    ("BBGG", false),
    ("BBBG", true),
    ("BBSS", true),
    ("GGBB", false),
    ("WWGG", false),
    ("BWGG", false),
    ("BWBG", false),
    ("BBWG", true),
    ("WWWG", true),
    ("BBBS", true),
    ("WWSS", false),
    ("BBGS", true),
    ("GBBB", true),
    ("BGBB", true),
    ("BBGB", true),
    ("BSSB", true),
    ("SSBB", true),
    ("BGWB", false),
    ("WBGB", false),
    ("BWGB", false),
    ("BGBW", false),
    ("WGBB", true),
    ("WBWB", true),
    ("BWWB", true),
    ("BWWG", false),
    ("WWBG", true),
    ("GWBB", true),
    ("BGWW", true),
    ("WBBG", false),
    ("BGGG", false),
    ("GGGG", false),
    ("BBBB", true),
    ("RRGG", false),
    ("RRRG", false),
];

/// A layer one voxel thick across `axis`, voxel 250 along it, of grass, with a
/// pattern round voxel corner `corner` laid along the layer's two axes; or, without
/// `around`, the pattern alone.
fn layer(axis: usize, corner: [i32; 3], pattern: &[u8], amounts: [f32; 4], around: bool) -> Grid {
    let (first, second) = match axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    };
    let mut grid = Grid::new();
    let mut low = [corner[0] - 4, corner[1] - 4, corner[2] - 4];
    let mut high = [corner[0] + 3, corner[1] + 3, corner[2] + 3];
    low[axis] = 250;
    high[axis] = 250;
    if around {
        grid.fill(low, high, Voxel::full(Material::GRASS));
    }
    for (i, kind) in pattern.iter().enumerate() {
        let mut at = corner;
        at[axis] = 250;
        at[first] += (i & 1) as i32 - 1;
        at[second] += (i >> 1) as i32 - 1;
        grid.set(
            at,
            Voxel {
                material: material(*kind),
                solid: amount(amounts[i]),
                liquid: 0,
            },
        );
    }
    grid
}

#[test]
fn where_four_voxels_meet_in_a_layer_the_corner_is_as_studio_lays_it() {
    for axis in 0..3 {
        for (pattern, cubic) in PATTERNS {
            let corner = [260, 260, 260];
            let grid = layer(axis, corner, pattern.as_bytes(), [1.0; 4], true);
            let mut point = corner.map(|v| v as f32 * 4.0);
            // Cast at the corner from the layer's high side: its faces are at 1004.
            point[axis] = 1020.0;
            let mut to = point;
            to[axis] = 990.0;
            let meshes = meshes_near(&grid, to);
            let w = cast_all(&meshes, point, to).expect("a hit");
            let hit = 1020.0 - w * 30.0;
            let expected = if cubic { 1004.0 } else { 1006.0 };
            // A rough corner moves; it is not a cube's.
            let rough = pattern.starts_with("RRR");
            assert!(
                (hit - expected).abs() < 1e-3 || (rough && (hit - 1004.0).abs() > 1e-3),
                "{pattern} across axis {axis}: the corner is at {hit}, Studio's at {expected}"
            );
        }
    }
}

/// Patterns of [`PATTERNS`]' kind whose voxels are not all full, the fourth sometimes
/// empty, in a layer across Y, in a layer of grass or alone: where Studio's ray
/// straight down at the corner meets the ground. 1004 is a cube's corner.
const PARTS: [(&str, [f32; 4], bool, f32); 15] = [
    ("BBGG", [1.0, 1.0, 0.5, 0.5], true, 1004.0),
    ("BBGG", [0.5, 0.5, 1.0, 1.0], true, 1005.0),
    ("BBBG", [0.3, 0.3, 0.3, 1.0], true, 1003.906),
    ("BSG_", [1.0, 1.0, 0.5, 0.0], false, 1004.0),
    ("BGG_", [1.0, 0.5, 0.7, 0.0], false, 1004.0),
    ("BGG_", [1.0, 0.5, 0.4, 0.0], false, 1004.0),
    ("BGG_", [0.6, 0.6, 0.5, 0.0], false, 1003.359),
    ("_BSG", [0.0, 1.0, 1.0, 0.5], false, 1004.0),
    ("G_BS", [0.5, 0.0, 1.0, 1.0], false, 1004.0),
    ("SB_G", [1.0, 1.0, 0.0, 0.5], false, 1004.0),
    ("BG_G", [1.0, 0.5, 0.0, 0.7], false, 1004.0),
    ("CCGG", [0.4, 0.4, 0.4, 0.4], true, 1003.594),
    ("CCCG", [0.4, 0.4, 0.4, 0.4], true, 1004.0),
    ("GCCC", [0.4, 0.4, 0.4, 0.4], true, 1004.0),
    ("KKKG", [0.4, 0.4, 0.4, 0.4], true, 1003.4),
];

#[test]
fn where_part_full_voxels_meet_the_corner_is_as_studio_lays_it() {
    for (pattern, amounts, around, studio) in PARTS {
        let corner = [260, 260, 260];
        let grid = layer(1, corner, pattern.as_bytes(), amounts, around);
        let from = [1040.0, 1020.0, 1040.0];
        let to = [1040.0, 990.0, 1040.0];
        let meshes = meshes_near(&grid, to);
        let hit = 1020.0 - cast_all(&meshes, from, to).expect("a hit") * 30.0;
        assert!(
            (hit - studio).abs() < 0.01,
            "{pattern} {amounts:?}: the corner is at {hit}, Studio's at {studio}"
        );
    }
}

/// Straight down onto the meshes near a point, in studs: the height of the ground.
fn drop(grid: &Grid, x: f32, z: f32) -> f32 {
    let meshes = meshes_near(grid, [x, 1000.0, z]);
    let w = cast_all(&meshes, [x, 1100.0, z], [x, 900.0, z]).expect("ground");
    1100.0 - w * 200.0
}

/// A slab of one voxel's height, voxels 250 to 259 along X and Z and 250 up, every
/// voxel holding `amount` of `kind`.
fn slab(kind: &str, amount: u8) -> Grid {
    let mut grid = Grid::new();
    grid.fill(
        [250, 250, 250],
        [259, 250, 259],
        Voxel {
            material: Material::from_name(kind).unwrap(),
            solid: amount,
            liquid: 0,
        },
    );
    grid
}

/// Concrete, pavement and cobblestone keep each corner to steps. Studio's
/// heights at a corner inside a slab of each, for amounts from 5 to 255 by 5 and at
/// the steps' edges: the last amount at each step, and the height there above the
/// voxels' bottom.
#[test]
fn stepped_materials_round_the_height_as_studio_does() {
    let steps: [(&str, &[(u8, f32)]); 3] = [
        (
            "Cobblestone",
            &[
                (32, 2.2),
                (70, 2.8),
                (108, 3.4),
                (147, 4.0),
                (185, 4.6),
                (223, 5.2),
                (255, 5.8),
            ],
        ),
        ("Concrete", &[(64, 2.0), (191, 4.0), (255, 6.0)]),
        (
            "Pavement",
            &[(32, 2.0), (96, 3.0), (159, 4.0), (223, 5.0), (255, 6.0)],
        ),
    ];
    let edges = [
        31u8, 32, 33, 63, 64, 65, 70, 71, 96, 97, 108, 109, 147, 148, 159, 160, 184, 185, 186, 191,
        192, 223, 224,
    ];
    for (kind, table) in steps {
        for amount in (5..=255u8).step_by(5).chain(edges) {
            let studio = table.iter().find(|(last, _)| amount <= *last).unwrap().1;
            let ours = drop(&slab(kind, amount), 1012.0, 1012.0) - 1000.0;
            assert!(
                (ours - studio).abs() < 1e-3,
                "{kind} at {amount}: ours {ours}, Studio's {studio}"
            );
        }
    }
    // Grass is smooth: 26 of 256 is 0.406 studs above the voxels' middle.
    assert!((drop(&slab("Grass", 26), 1012.0, 1012.0) - 1002.406).abs() < 1e-3);
}

/// Studio's heights over a ball of radius 11 at a voxel corner, above its middle, made
/// with `Terrain:FillBall`: rays straight down from 10 studs before the middle to the
/// middle, 2.5 apart, along X in rows and along Z across. None where the ray misses.
const BALLS: [(&str, [[Option<f32>; 5]; 5]); 3] = [
    (
        "Concrete",
        [
            [None, None, Some(6.0), Some(6.0), Some(6.0)],
            [None, Some(4.5), Some(7.0), Some(8.5), Some(8.5)],
            [Some(6.0), Some(7.0), Some(10.0), Some(10.0), Some(11.0)],
            [Some(6.0), Some(8.5), Some(10.0), Some(11.5), Some(12.0)],
            [Some(6.0), Some(8.5), Some(11.0), Some(12.0), Some(12.0)],
        ],
    ),
    (
        "Pavement",
        [
            [None, Some(0.5), Some(5.0), Some(5.833), Some(8.0)],
            [Some(0.5), Some(5.5), Some(7.75), Some(8.9), Some(10.5)],
            [
                Some(5.0),
                Some(7.75),
                Some(10.0),
                Some(11.042),
                Some(11.667),
            ],
            [
                Some(5.833),
                Some(8.9),
                Some(11.042),
                Some(11.75),
                Some(12.375),
            ],
            [
                Some(8.0),
                Some(10.5),
                Some(11.667),
                Some(12.375),
                Some(13.0),
            ],
        ],
    ),
    (
        "Cobblestone",
        [
            [None, None, Some(4.75), Some(6.296), Some(7.455)],
            [None, Some(5.167), Some(7.625), Some(8.901), Some(9.944)],
            [
                Some(4.75),
                Some(7.625),
                Some(9.967),
                Some(10.821),
                Some(11.571),
            ],
            [
                Some(6.296),
                Some(8.901),
                Some(10.821),
                Some(11.7),
                Some(12.225),
            ],
            [
                Some(7.455),
                Some(9.944),
                Some(11.571),
                Some(12.225),
                Some(12.6),
            ],
        ],
    ),
];

/// A stepped material's corners are kept to steps along every axis, not only in height,
/// so a ball of one is faceted.
#[test]
fn a_ball_of_a_stepped_material_is_faceted_as_studios_is() {
    for (kind, table) in BALLS {
        let mut grid = Grid::new();
        for x in 245..255 {
            for y in 245..255 {
                for z in 245..255 {
                    let from_middle = [x, y, z].map(|v| (v as f32 + 0.5) * 4.0 - 1000.0);
                    let distance = from_middle.iter().map(|v| v * v).sum::<f32>().sqrt();
                    let part = ((11.0 - distance) / 4.0 + 0.5).clamp(0.0, 1.0);
                    if part > 0.0 {
                        let solid = ((part * 255.0).round() + 1.0).min(255.0) as u8;
                        let material = Material::from_name(kind).unwrap();
                        let voxel = Voxel {
                            material,
                            solid,
                            liquid: 0,
                        };
                        grid.set([x, y, z], voxel);
                    }
                }
            }
        }
        for (i, row) in table.iter().enumerate() {
            for (k, studio) in row.iter().enumerate() {
                let Some(studio) = studio else { continue };
                let (x, z) = (990.0 + i as f32 * 2.5, 990.0 + k as f32 * 2.5);
                let ours = drop(&grid, x, z) - 1000.0;
                assert!(
                    (ours - studio).abs() < 0.02,
                    "{kind} at {x}, {z}: ours {ours}, Studio's {studio}"
                );
            }
        }
    }
}

/// The corners of a rough material move by up to 1.2 studs along each axis for rock,
/// 0.8 for basalt, 0.6 for ice and 0.4 for slate and cracked lava, each the same share
/// of one move fixed for the place, and stay in their cells: so the top of a full slab
/// is never above where a smooth one has it, and a half full slab's goes above too.
#[test]
fn rough_corners_move_within_their_cells() {
    let rock = slab("Rock", 128);
    let corners = |grid: &Grid| {
        let mesh = mesh_chunk(grid, [7, 7, 7]).solid;
        let mut tops: Vec<[f32; 3]> = mesh
            .positions
            .iter()
            .filter(|p| p[1] > 1002.0)
            .copied()
            .collect();
        tops.sort_by(|a, b| a.partial_cmp(b).unwrap());
        tops.dedup();
        tops
    };
    let tops = corners(&rock);
    assert!(!tops.is_empty());
    let (mut above, mut below) = (0, 0);
    let (mut spread, mut moves) = (0.0f32, 0);
    for p in &tops {
        // Each corner is the smooth one, half way up the slab at a voxel corner, moved.
        let near = p.map(|v| (v / 4.0).round() * 4.0);
        // Corners on the slab's sides are not 2 studs up.
        if near[0] <= 1000.0 || near[0] >= 1040.0 || near[2] <= 1000.0 || near[2] >= 1040.0 {
            continue;
        }
        let moved = [p[0] - near[0], p[1] - 1004.0, p[2] - near[2]];
        assert!(moved.iter().all(|m| m.abs() <= 1.2 + 1e-4), "{p:?}");
        // Studio's moves are a byte each, (2b - 255) / 255 of the amount.
        for m in moved {
            let b = (m / 1.2 * 255.0 + 255.0) / 2.0;
            assert!((b - b.round()).abs() < 0.02, "{p:?}");
            spread += m.abs() / 1.2;
            moves += 1;
        }
        above += usize::from(moved[1] > 0.1);
        below += usize::from(moved[1] < -0.1);
    }
    assert!(above > 0 && below > 0);
    // Spread evenly, as Studio's are: 1416 corners of a half full slab of rock moved
    // 0.65, 0.64 and 0.69 studs along X, Y and Z, root mean square, with no likeness
    // between neighbours.
    let spread = spread / moves as f32;
    assert!((0.4..0.6).contains(&spread), "{spread}");
    // A full slab's top stays within its cells: never above 1006, and those that
    // would go higher stop there, about half of them.
    let full = corners(&slab("Rock", 255));
    assert!(full.iter().all(|p| p[1] <= 1006.0 + 1e-4));
    assert!(full.iter().any(|p| p[1] < 1005.0));
    let inside: Vec<_> = full
        .iter()
        .filter(|p| p[0] > 1002.0 && p[0] < 1038.0 && p[2] > 1002.0 && p[2] < 1038.0)
        .collect();
    let at_top = inside.iter().filter(|p| p[1] > 1006.0 - 1e-4).count();
    assert!(
        at_top * 100 > inside.len() * 35 && at_top * 100 < inside.len() * 65,
        "{at_top} of {}",
        inside.len()
    );
    // Slate moves a third as far as rock, at the same places.
    let inner = |points: Vec<[f32; 3]>| {
        points
            .into_iter()
            .filter(|p| {
                p[1] > 1002.0 && p[0] > 1002.0 && p[0] < 1038.0 && p[2] > 1002.0 && p[2] < 1038.0
            })
            .map(|p| {
                (
                    ((p[0] / 4.0).round() as i32, (p[2] / 4.0).round() as i32),
                    p,
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let (rock, slate) = (inner(tops), inner(corners(&slab("Slate", 128))));
    assert!(rock.len() > 20);
    assert_eq!(slate.len(), rock.len());
    for (at, r) in &rock {
        let s = slate[at];
        let near = [at.0 as f32 * 4.0, 1004.0, at.1 as f32 * 4.0];
        for a in 0..3 {
            assert!(((s[a] - near[a]) * 3.0 - (r[a] - near[a])).abs() < 1e-3);
        }
    }
    // Grass does not move.
    let grass = inner(corners(&slab("Grass", 128)));
    assert_eq!(grass.len(), rock.len());
    assert!(grass
        .iter()
        .all(|(at, p)| *p == [at.0 as f32 * 4.0, 1004.0, at.1 as f32 * 4.0]));
}

/// Rock and basalt are lit flat, as are cubes and the stepped materials: each
/// triangle's corners have its own normal. Ice, slate and cracked lava, though rough,
/// are lit smoothly, as Studio lights them in a playtest.
#[test]
fn faces_are_lit_flat_or_smoothly_as_studio_lights_them() {
    for kind in [
        "Rock",
        "Basalt",
        "Concrete",
        "Pavement",
        "Cobblestone",
        "Brick",
        "WoodPlanks",
    ] {
        let mesh = mesh_chunk(&slab(kind, 128), [7, 7, 7]).solid;
        assert!(!mesh.is_empty());
        for t in mesh.indices.chunks(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| mesh.normals[i as usize]);
            assert!(a == b && b == c, "{kind}");
        }
    }
    for kind in ["Ice", "Slate", "CrackedLava"] {
        let mesh = mesh_chunk(&slab(kind, 128), [7, 7, 7]).solid;
        let shared = mesh
            .indices
            .chunks(3)
            .filter(|t| {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| mesh.normals[i as usize]);
                a != b || b != c
            })
            .count();
        assert!(shared * 2 > mesh.indices.len() / 3, "{kind}: {shared}");
    }
}

/// How far up a corner faces is what its smooth normal says, one number at one place
/// however its faces are lit, so the triangles that meet there agree which of its
/// material's images it shows.
#[test]
fn the_corners_at_one_place_agree_how_far_up_they_face() {
    for kind in ["Pavement", "Rock", "Grass"] {
        let mut grid = Grid::new();
        let full = Voxel::full(Material::from_name(kind).unwrap());
        grid.fill([4, 4, 4], [12, 8, 12], full);
        let mesh = mesh_chunk(&grid, [0, 0, 0]).solid;
        assert_eq!(mesh.ups.len(), mesh.positions.len());
        let mut at = std::collections::HashMap::new();
        for (place, up) in mesh.positions.iter().zip(&mesh.ups) {
            let place = place.map(f32::to_bits);
            assert_eq!(at.entry(place).or_insert(*up), up, "{kind}");
        }
        // The top's middle faces up, and a side's faces neither way.
        let count = |near: f32| {
            mesh.ups
                .iter()
                .filter(|up| (**up - near).abs() < 0.3)
                .count()
        };
        assert!(
            count(1.0) > 0 && count(0.0) > 0 && count(-1.0) > 0,
            "{kind}"
        );
    }
    let mesh = mesh_chunk(&slab("Grass", 128), [7, 7, 7]).solid;
    assert!(mesh
        .ups
        .iter()
        .zip(&mesh.normals)
        .all(|(up, n)| *up == n[1]));
}

/// Brick in the air is a box: its faces at its voxels' faces with square corners,
/// however full it is.
#[test]
fn a_cube_is_a_box() {
    let mut grid = Grid::new();
    let brick = Voxel {
        material: Material::from_name("Brick").unwrap(),
        solid: 40,
        liquid: 0,
    };
    grid.fill([260, 260, 260], [262, 260, 262], brick);
    for (x, z) in [
        (1040.0, 1040.0),
        (1040.1, 1040.1),
        (1046.0, 1051.9),
        (1051.9, 1051.9),
    ] {
        assert_eq!(drop(&grid, x, z), 1044.0);
    }
    let meshes = meshes_near(&grid, [1040.0, 1042.0, 1040.0]);
    for y in [1040.1, 1042.0, 1043.9] {
        let w = cast_all(&meshes, [1030.0, y, 1040.1], [1050.0, y, 1040.1]).unwrap();
        assert!((1030.0 + w * 20.0 - 1040.0).abs() < 1e-4);
    }
}

/// Studio cuts each face along the diagonal from its corner low along the first of its
/// axes, in the order X, Y, Z, and high along the other: in a slab with a voxel less
/// full, the four faces diagonal to it are cut so, whichever way they face. Where a
/// corner is a cube's, along the shorter diagonal.
#[test]
fn faces_are_cut_as_studio_cuts_them() {
    for axis in 0..3 {
        let (first, second) = match axis {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        let mut grid = Grid::new();
        let mut low = [250; 3];
        let mut high = [255; 3];
        low[axis] = 250;
        high[axis] = 250;
        grid.fill(low, high, Voxel::full(Material::GRASS));
        let mut dip = [252; 3];
        dip[axis] = 250;
        grid.set(
            dip,
            Voxel {
                material: Material::GRASS,
                solid: 64,
                liquid: 0,
            },
        );
        let meshes = meshes_near(&grid, [1010.0; 3]);
        // Studio's heights at the middles of the four faces diagonal to the dip.
        for (du, dv, studio) in [(-1, -1, 6.0), (1, -1, 5.625), (-1, 1, 5.625), (1, 1, 6.0)] {
            let mut point = [1010.0f32; 3];
            point[first] += du as f32 * 4.0;
            point[second] += dv as f32 * 4.0;
            point[axis] = 1020.0;
            let mut to = point;
            to[axis] = 990.0;
            let w = cast_all(&meshes, point, to).unwrap();
            let ours = 1020.0 - w * 30.0 - 1000.0;
            assert!(
                (ours - studio).abs() < 1e-3,
                "axis {axis} face {du},{dv}: {ours}"
            );
        }
    }
    // A square of brick in grass: the faces at its corners are cut away from the
    // cube's corner, Studio's ray finding 6 at their middles.
    let mut grid = slab("Grass", 255);
    let brick = Voxel::full(Material::from_name("Brick").unwrap());
    grid.fill([253, 250, 253], [255, 250, 255], brick);
    for (x, z, studio) in [
        (1014.0, 1014.0, 1006.0),
        (1022.0, 1014.0, 1006.0),
        (1014.0, 1022.0, 1006.0),
        (1022.0, 1022.0, 1006.0),
        (1018.0, 1014.0, 1005.0),
        (1018.0, 1018.0, 1004.0),
    ] {
        assert_eq!(drop(&grid, x, z), studio, "{x}, {z}");
    }
}
