use super::*;
use crate::{Pose, Vertex};

/// How many corners a tube has round it and along it.
const ROUND: usize = 16;
const LONG: usize = 9;

/// A tube along Y from `low` to `high`, as wide as `wide` says at each height, whose
/// image runs round it and up it. The heights of its image are those of the whole tube
/// from -2 to 2, so that tubes of parts of it pair with it.
fn tube(low: f32, high: f32, wide: impl Fn(f32) -> f32) -> Mesh {
    fine_tube([ROUND, LONG], low, high, wide)
}

/// As [`tube`], with this many corners round it and along it.
fn fine_tube([round, long]: [usize; 2], low: f32, high: f32, wide: impl Fn(f32) -> f32) -> Mesh {
    let mut mesh = Mesh::default();
    for row in 0..long {
        let share = row as f32 / (long - 1) as f32;
        let y = low + (high - low) * share;
        // The last column is where the image meets itself.
        for column in 0..=round {
            let turn = column as f32 / round as f32;
            let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
            let (sin, cos) = if column == round {
                (0.0, 1.0)
            } else {
                (sin, cos)
            };
            mesh.vertices.push(Vertex {
                position: [cos * wide(y), y, -sin * wide(y)],
                normal: [cos, 0.0, -sin],
                uv: [turn, (y + 2.0) / 4.0],
                color: [255; 4],
            });
        }
    }
    let across = round + 1;
    for row in 0..long - 1 {
        for column in 0..round {
            let a = (row * across + column) as u32;
            let (b, up) = (a + 1, across as u32);
            mesh.triangles.extend([[a, b, b + up], [a, b + up, a + up]]);
        }
    }
    mesh
}

fn cage(mesh: Mesh) -> Cage {
    Cage {
        mesh: Arc::new(mesh),
        origin: Frame::IDENTITY,
        by: [1.0; 3],
    }
}

fn at(position: [f32; 3]) -> Frame {
    Frame {
        position,
        ..Frame::IDENTITY
    }
}

/// A limb with that surface, which stands at `rest`.
fn limb(name: &str, rest: Frame, surface: Mesh) -> Limb {
    Limb {
        name: name.to_owned(),
        rest,
        size: [2.0, 2.0, 2.0],
        cage: Some(cage(surface)),
        mesh: None,
        bones: Vec::new(),
    }
}

/// A sleeve made over a tube of one stud, whose cloth is 0.1 off it and whose outside is
/// 0.2 off it.
fn layer(puffiness: f32) -> Layer {
    Layer {
        at: Frame::IDENTITY,
        inner: cage(tube(-2.0, 2.0, |_| 1.0)),
        outer: cage(tube(-2.0, 2.0, |_| 1.2)),
        puffiness,
    }
}

fn garment(layer: usize) -> Garment {
    let mesh = tube(-2.0, 2.0, |_| 1.1);
    Garment {
        stretch: Stretch {
            by: [1.0; 3],
            middle: [0.0; 3],
        },
        mesh: Arc::new(mesh),
        layer,
        bind: Frame::IDENTITY,
        shrink: 0.0,
        auto_skin: AutoSkin::Off,
        bones: Vec::new(),
        maps: Vec::new(),
        shaping: 0.0,
    }
}

/// How far from the axis each point is, the least and the most.
fn width(mesh: &Mesh) -> (f32, f32) {
    let wide = mesh.vertices.iter().map(|vertex| {
        let [x, _, z] = vertex.position;
        x.hypot(z)
    });
    wide.fold((f32::INFINITY, 0.0), |(low, high), n| {
        (low.min(n), high.max(n))
    })
}

fn near(found: (f32, f32), wanted: f32) {
    let off = (found.0 - wanted).abs().max((found.1 - wanted).abs());
    assert!(off < 0.015, "{found:?} is not {wanted}");
}

#[test]
fn a_garment_takes_the_width_of_the_body_and_keeps_its_own_thickness() {
    for wide in [0.5, 1.0, 2.0] {
        let body = [limb("Torso", Frame::IDENTITY, tube(-2.0, 2.0, |_| wide))];
        let made = fit(&body, &[layer(1.0)], &garment(0)).unwrap();
        near(width(&made), wide + 0.1);
        assert!(made.bones.is_empty());
    }
}

/// The body's surface is in two parts, elsewhere than the garment was made over, and one
/// of them on its side.
#[test]
fn a_garment_goes_where_the_parts_of_the_body_are() {
    let lower = limb("Lower", at([5.0, 0.0, 0.0]), tube(-2.0, 0.0, |_| 1.0));
    let mut upper = limb("Upper", at([5.0, 0.0, 0.0]), tube(0.0, 2.0, |_| 1.0));
    upper.rest.rotation = [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
    let made = fit(&[lower, upper], &[layer(1.0)], &garment(0)).unwrap();
    let top = made.vertices.last().unwrap();
    // The end of the sleeve now looks along X.
    assert!((top.position[0] - 7.0).abs() < 0.02, "{:?}", top.position);
    assert!((top.position[1] + 1.1).abs() < 0.03, "{:?}", top.position);
    assert!(top.normal[1] < -0.95, "{:?}", top.normal);
    let foot = made.vertices[0].position;
    assert!((foot[0] - 6.1).abs() < 0.02 && (foot[1] + 2.0).abs() < 0.02);
}

#[test]
fn a_garment_lies_on_the_one_beneath_as_far_as_it_is_lifted() {
    let body = [limb("Torso", Frame::IDENTITY, tube(-2.0, 2.0, |_| 1.0))];
    let of = |puffiness: f32, number: usize| {
        let layers = [layer(1.0), layer(puffiness)];
        width(&fit(&body, &layers, &garment(number)).unwrap())
    };
    near(of(1.0, 0), 1.1);
    near(of(1.0, 1), 1.3);
    // Pressed half flat, and then wholly.
    near(of(0.5, 0), 1.05);
    near(of(0.5, 1), 1.2);
    near(of(0.0, 1), 1.1);
    let flat = of(0.0, 0);
    assert!(flat.0 > 1.0 && flat.1 < 1.01, "{flat:?}");
    // It is pressed flat itself.
    assert!(of(-1.0, 1).1 < 1.01);
}

#[test]
fn a_garment_shrinks_and_grows_and_the_next_does_not_feel_it() {
    let body = [limb("Torso", Frame::IDENTITY, tube(-2.0, 2.0, |_| 1.0))];
    for (shrink, wide) in [(1.0, 1.0), (0.5, 1.05), (-1.0, 1.2)] {
        let garment = Garment {
            shrink,
            ..garment(0)
        };
        near(width(&fit(&body, &[layer(1.0)], &garment).unwrap()), wide);
    }
}

#[test]
fn a_garment_with_the_bones_of_the_body_bends_with_it() {
    let body = [
        limb("Lower", Frame::IDENTITY, tube(-2.0, 0.0, |_| 1.0)),
        limb("Upper", Frame::IDENTITY, tube(0.0, 2.0, |_| 1.0)),
    ];
    let garment = Garment {
        auto_skin: AutoSkin::Override,
        ..garment(0)
    };
    let made = fit(&body, &[layer(1.0)], &garment).unwrap();
    let pose = Pose {
        bones: vec![
            (limb_bone(0).into(), Frame::IDENTITY),
            (limb_bone(1).into(), at([0.0, 3.0, 0.0])),
        ],
        scale: [1.0; 3],
        ..Pose::default()
    };
    let posed = made.posed(&pose);
    for (was, now) in made.vertices.iter().zip(&posed.vertices) {
        let moved = now.position[1] - was.position[1];
        match was.position[1] {
            y if y < -0.1 => assert!(moved.abs() < 1e-4, "{y} {moved}"),
            y if y > 0.6 => assert!((moved - 3.0).abs() < 1e-4, "{y} {moved}"),
            _ => assert!((-1e-4..3.001).contains(&moved)),
        }
    }
}

/// Bones of a garment's own are those of the body with the same name, wherever the file
/// has them, and one that is kept has none of the body's.
#[test]
fn a_garment_keeps_the_bones_it_came_with() {
    let body = [
        limb("Lower", Frame::IDENTITY, tube(-2.0, 0.0, |_| 1.0)),
        limb("Upper", Frame::IDENTITY, tube(0.0, 2.0, |_| 1.0)),
    ];
    let mut mesh = tube(-2.0, 2.0, |_| 1.1);
    let bone = |name: &str, parent| Bone {
        name: name.to_owned(),
        parent,
        rest: at([9.0, 9.0, 9.0]),
    };
    mesh.bones = vec![
        bone("Upper", None),
        bone("Tip", Some(0)),
        bone("Tail", None),
    ];
    let count = mesh.vertices.len();
    let whole = |bone| [(bone, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)];
    mesh.weights = (0..count).map(|n| whole((n % 3) as u16)).collect();
    for auto_skin in [AutoSkin::Off, AutoSkin::Preserve] {
        let garment = Garment {
            mesh: Arc::new(mesh.clone()),
            auto_skin,
            bones: vec!["Tail".to_owned()],
            ..garment(0)
        };
        let made = fit(&body, &[layer(1.0)], &garment).unwrap();
        let name = |vertex: usize| &*made.bones[usize::from(made.weights[vertex][0].0)].name;
        assert_eq!([name(0), name(1), name(2)], ["#1", "#1", "Tail"]);
    }
}

#[test]
fn what_follows_takes_the_bones_of_the_nearest_that_leads() {
    let mut mesh = tube(-2.0, 2.0, |_| 1.1);
    let bone = |name: &str| Bone {
        name: name.to_owned(),
        parent: None,
        rest: Frame::IDENTITY,
    };
    mesh.bones = vec![bone("RBX_Leader"), bone("RBX_Follower")];
    // Only the lowest row leads.
    let whole = |bone| [(bone, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)];
    let count = mesh.vertices.len();
    mesh.weights = (0..count).map(|n| whole(u16::from(n > ROUND))).collect();
    let body = [
        limb("Lower", Frame::IDENTITY, tube(-2.0, 0.0, |_| 1.0)),
        limb("Upper", Frame::IDENTITY, tube(0.0, 2.0, |_| 1.0)),
    ];
    let garment = Garment {
        mesh: Arc::new(mesh),
        auto_skin: AutoSkin::Override,
        ..garment(0)
    };
    let made = fit(&body, &[layer(1.0)], &garment).unwrap();
    assert!(made.weights.iter().all(|weights| weights[0] == (1, 1.0)));
}

/// Where the body has no surface the garment goes on as beside it.
#[test]
fn a_garment_longer_than_the_body_goes_on() {
    let body = [limb("Torso", Frame::IDENTITY, tube(-2.0, 0.0, |_| 1.5))];
    let made = fit(&body, &[layer(1.0)], &garment(0)).unwrap();
    let (low, high) = width(&made);
    assert!(low > 1.4 && high < 1.62, "{low} {high}");
}

#[test]
fn a_body_with_no_surface_leaves_a_garment_its_shape_and_gives_it_bones() {
    let mut limbs = vec![
        limb("Lower", at([0.0, -1.0, 0.0]), Mesh::default()),
        limb("Upper", at([0.0, 1.0, 0.0]), Mesh::default()),
    ];
    for limb in &mut limbs {
        limb.cage = None;
    }
    let garment = Garment {
        auto_skin: AutoSkin::Preserve,
        ..garment(0)
    };
    let made = fit(&limbs, &[layer(1.0)], &garment).unwrap();
    near(width(&made), 1.1);
    assert_eq!(made.weights[0][0].0, 1);
    assert_eq!(made.weights.last().unwrap()[0].0, 2);
}

/// A cage whose corners are none of the body's still finds its place, between them.
#[test]
fn cages_of_other_corners_pair_by_their_images() {
    let body = [limb("Torso", Frame::IDENTITY, tube(-2.0, 2.0, |_| 1.5))];
    let mut own = layer(1.0);
    own.inner = cage(tube(-1.9, 1.7, |_| 1.0));
    own.outer = cage(tube(-1.9, 1.7, |_| 1.2));
    let made = fit(&body, &[own], &garment(0)).unwrap();
    near(width(&made), 1.6);
}

#[test]
fn a_garment_whose_cage_has_no_surface_is_not_fitted() {
    let body = [limb("Torso", Frame::IDENTITY, tube(-2.0, 2.0, |_| 1.5))];
    let mut own = layer(1.0);
    own.inner = cage(Mesh::default());
    assert!(fit(&body, &[own], &garment(0)).is_none());
}

/// The body is wide at the top. The part of the sleeve that a map holds stays a tube,
/// as wide as its middle.
#[test]
fn a_map_has_a_patch_keep_its_shape() {
    let body = [limb(
        "Torso",
        Frame::IDENTITY,
        tube(-2.0, 2.0, |y| 1.0 + 0.4 * (y + 2.0)),
    )];
    let widths = |maps: Vec<FitMap>, shaping: f32| {
        let garment = Garment {
            maps,
            shaping,
            ..garment(0)
        };
        let made = fit(&body, &[layer(1.0)], &garment).unwrap();
        let of = |row: usize| {
            let [x, _, z] = made.vertices[row * (ROUND + 1)].position;
            x.hypot(z)
        };
        (of(5), of(8))
    };
    let (low, high) = widths(Vec::new(), 0.0);
    assert_eq!(
        widths(Vec::new(), 1.0),
        (low, high),
        "it is of the maps alone"
    );
    assert!(high - low > 0.5, "{low} {high}");
    for keeps in [
        Keeps::RotateUniformScale,
        Keeps::UniformScale,
        Keeps::NonUniformScale,
    ] {
        // The upper half of the body, which is the lower of the image.
        let map = FitMap {
            keeps,
            width: 1,
            height: 2,
            red: vec![0, 255],
            axes: Frame::IDENTITY.rotation,
        };
        let (low, high) = widths(vec![map.clone()], 0.0);
        assert!((high - low).abs() < 0.02, "{keeps:?} {low} {high}");
        // One that grows alike every way is held back by its length, which stays.
        assert!(low > 1.9 && low < 2.7, "{keeps:?} {low}");
        // Let go of the body, it is as wide as it was made: the seam, which counts twice,
        // has its middle a little to one side.
        let (_, own) = widths(vec![map.clone()], 1.0);
        let [x, _, z] = garment(0).mesh.vertices[8 * (ROUND + 1)].position;
        assert!(
            (own - x.hypot(z)).abs() < 0.1,
            "{keeps:?} {own} {}",
            x.hypot(z)
        );
        let (_, half) = widths(vec![map], 0.5);
        assert!((half - (own + high) / 2.0).abs() < 0.02, "{keeps:?} {half}");
    }
}

#[test]
fn a_mesh_is_reshaped_from_one_cage_to_another() {
    let from = cage(tube(-2.0, 2.0, |_| 1.0));
    let to = cage(tube(-2.0, 2.0, |y| 1.0 + y.abs()));
    let reshape = Reshape::new(&from, &to).unwrap();
    let [x, y, z] = reshape.point([1.0, 2.0, 0.0]);
    assert!((x - 3.0).abs() < 1e-3 && (y - 2.0).abs() < 1e-3 && z.abs() < 1e-3);
    let mesh = tube(-2.0, 2.0, |_| 0.9);
    let stretch = Stretch::to_fill(&mesh, [1.8, 4.0, 1.8]);
    let made = reshape.mesh(&mesh, stretch);
    let (low, high) = made.bounds();
    assert!(
        (high[0] - 2.9).abs() < 0.1 && (low[1] + 2.0).abs() < 0.1,
        "{high:?}"
    );
    let mut other = tube(-2.0, 2.0, |_| 1.0);
    for vertex in &mut other.vertices {
        vertex.uv = [5.0, 5.0];
    }
    assert!(Reshape::new(&from, &cage(other)).is_none());
}

/// Not a check: prints how long it takes to fit a garment of 6,000 corners over two
/// others to a body of 15 parts. Run it with `cargo test -p placewright-mesh --release --
/// --ignored --nocapture fitting`.
#[test]
#[ignore = "a measurement, not a check"]
// A test runs on this machine alone, where there is a clock.
#[allow(clippy::disallowed_types)]
fn the_cost_of_fitting_a_garment() {
    let step = 4.0 / 15.0;
    let body: Vec<Limb> = (0..15)
        .map(|n| {
            let low = -2.0 + step * n as f32;
            let surface = fine_tube([24, 5], low, low + step, |_| 1.3);
            limb(&format!("Limb{n}"), Frame::IDENTITY, surface)
        })
        .collect();
    let whole = |wide: f32| cage(fine_tube([32, 48], -2.0, 2.0, |_| wide));
    let layers: Vec<Layer> = (0..3)
        .map(|_| Layer {
            inner: whole(1.0),
            outer: whole(1.2),
            ..layer(1.0)
        })
        .collect();
    let garment = Garment {
        mesh: Arc::new(fine_tube([99, 60], -2.0, 2.0, |_| 1.1)),
        ..garment(2)
    };
    let started = std::time::Instant::now();
    let made = fit(&body, &layers, &garment).unwrap();
    let took = started.elapsed().as_secs_f64() * 1e3;
    println!("{} corners in {took:.1} ms", made.vertices.len());
}

/// A box of a body with no image of its own to pair by.
fn plain_limb(name: &str, middle: [f32; 3], size: [f32; 3]) -> Limb {
    let mut surface = cage(plain_cage(0.1));
    surface.by = size;
    Limb {
        cage: Some(surface),
        size,
        ..limb(name, at(middle), Mesh::default())
    }
}

/// Tubes one after another in one mesh, each `off` its middle.
fn tubes(of: &[([f32; 3], f32, f32)], thick: f32) -> Mesh {
    let mut all = Mesh::default();
    for (number, (middle, half, wide)) in of.iter().enumerate() {
        let one = fine_tube([32, 17], -half, *half, |_| wide + thick);
        let first = all.vertices.len() as u32;
        all.vertices.extend(one.vertices.into_iter().map(|vertex| {
            let [x, y, z] = vertex.position;
            let [u, v] = vertex.uv;
            Vertex {
                position: [x + middle[0], y + middle[1], z + middle[2]],
                uv: [(u + number as f32) / 4.0, v],
                ..vertex
            }
        }));
        let triangles = one.triangles.iter();
        all.triangles
            .extend(triangles.map(|corners| corners.map(|n| n + first)));
    }
    all
}

/// A jacket made over a round body with thin arms, on a body of boxes that shares no
/// image with it: each sleeve goes round its arm and the rest round the chest.
#[test]
fn a_garment_goes_on_a_plain_body_by_where_it_is() {
    let chest = [2.0, 1.7, 1.0];
    let arm = [1.0, 1.7, 1.0];
    let body = [
        plain_limb("UpperTorso", [0.0; 3], chest),
        plain_limb("LeftUpperArm", [-1.5, 0.0, 0.0], arm),
        plain_limb("RightUpperArm", [1.5, 0.0, 0.0], arm),
    ];
    let made_over = [
        ([0.0; 3], 0.8, 0.7),
        ([-1.4, 0.0, 0.0], 0.8, 0.3),
        ([1.4, 0.0, 0.0], 0.8, 0.3),
    ];
    let thick = 0.08;
    let jacket = Layer {
        inner: cage(tubes(&made_over, 0.0)),
        outer: cage(tubes(&made_over, thick)),
        ..layer(1.0)
    };
    let mesh = tubes(&made_over, thick);
    let each = mesh.vertices.len() / 3;
    let jacket_mesh = Garment {
        mesh: Arc::new(mesh),
        auto_skin: AutoSkin::Override,
        ..garment(0)
    };
    let made = fit(&body, &[jacket], &jacket_mesh).unwrap();
    for (number, (vertex, weights)) in made.vertices.iter().zip(&made.weights).enumerate() {
        let limb = &body[number / each];
        let most = weights.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        let bone = &made.bones[usize::from(most.0)].name;
        assert_eq!(*bone, limb_bone(number / each), "{number}");
        // How far outside the box it is.
        let on = limb.rest.inverse().place(vertex.position);
        let over = [0, 1, 2].map(|axis| on[axis].abs() - limb.size[axis] / 2.0);
        let off = over.into_iter().fold(f32::NEG_INFINITY, f32::max);
        assert!(off > 0.0 && off < 0.2, "{number}: {off}");
    }
}

/// A garment over one that is itself on a plain body still pairs with that by its image.
#[test]
fn a_second_layer_lies_on_the_first_on_a_plain_body() {
    let body = [plain_limb("UpperTorso", [0.0; 3], [2.0, 4.0, 2.0])];
    let one = fit(&body, &[layer(1.0)], &garment(0)).unwrap();
    let two = fit(&body, &[layer(1.0), layer(1.0)], &garment(1)).unwrap();
    let further = |(low, _): (f32, f32), (under, _): (f32, f32)| low > under + 0.1;
    assert!(further(width(&two), width(&one)));
}
