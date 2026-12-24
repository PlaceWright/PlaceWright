use super::shapes::ROUND;
use super::*;

const LEVEL: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

fn at(solid: Solid, size: [f32; 3], position: [f32; 3]) -> Solid {
    solid.placed(size, LEVEL, position)
}

#[track_caller]
fn takes(solid: &Solid, wanted: f64) {
    let found = solid.volume();
    assert!(
        (found - wanted).abs() < 1e-3 * wanted.max(1.0),
        "{found} for {wanted}"
    );
    let mesh = solid.clone().into_mesh();
    // Closed: every side of a triangle is another's, the other way about.
    let mut sides: HashMap<[[i64; 3]; 2], i32> = HashMap::new();
    for triangle in &mesh.triangles {
        let corner = |n: usize| {
            let at = mesh.vertices[triangle[n] as usize].position;
            at.map(|n| (f64::from(n) * 1000.0).round() as i64)
        };
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let (a, b) = (corner(a), corner(b));
            if a < b {
                *sides.entry([a, b]).or_default() += 1;
            } else if b < a {
                *sides.entry([b, a]).or_default() -= 1;
            }
        }
    }
    let open = sides.values().filter(|n| **n != 0).count();
    assert_eq!(open, 0, "sides that meet nothing");
}

#[test]
fn each_shape_is_closed_and_faces_outwards() {
    takes(&Solid::block(), 1.0);
    takes(&Solid::wedge(), 0.5);
    takes(&Solid::corner_wedge(), 1.0 / 3.0);
    let ball = Solid::ball();
    assert!((ball.volume() / (std::f64::consts::PI / 6.0) - 1.0).abs() < 0.03);
    takes(&ball, ball.volume());
    let cylinder = Solid::cylinder();
    assert!((cylinder.volume() / (std::f64::consts::PI / 4.0) - 1.0).abs() < 0.03);
    takes(&cylinder, cylinder.volume());
    for solid in [ball, cylinder] {
        assert_eq!(solid.bounds(), ([-0.5; 3], [0.5; 3]));
    }
}

#[test]
fn two_blocks_are_joined_cut_and_crossed() {
    let a = at(Solid::block(), [2.0; 3], [0.0; 3]);
    let b = at(Solid::block(), [2.0; 3], [1.0, 1.0, 1.0]);
    takes(&a.join(&b, Join::Union).unwrap(), 15.0);
    takes(&a.join(&b, Join::Subtract).unwrap(), 7.0);
    takes(&a.join(&b, Join::Intersect).unwrap(), 1.0);
}

#[test]
fn blocks_that_share_faces_keep_each_once() {
    let a = at(Solid::block(), [2.0; 3], [0.0; 3]);
    let beside = at(Solid::block(), [2.0; 3], [2.0, 0.0, 0.0]);
    takes(&a.join(&beside, Join::Union).unwrap(), 16.0);
    takes(&a.join(&beside, Join::Subtract).unwrap(), 8.0);
    assert!(a.join(&beside, Join::Intersect).unwrap().is_empty());
    // Flush with three of its faces, and the same block.
    let corner = at(Solid::block(), [1.0; 3], [0.5; 3]);
    takes(&a.join(&corner, Join::Union).unwrap(), 8.0);
    takes(&a.join(&corner, Join::Subtract).unwrap(), 7.0);
    takes(&a.join(&corner, Join::Intersect).unwrap(), 1.0);
    takes(&a.join(&a, Join::Union).unwrap(), 8.0);
    assert!(a.join(&a, Join::Subtract).unwrap().is_empty());
    takes(&a.join(&a, Join::Intersect).unwrap(), 8.0);
}

#[test]
fn a_hole_is_cut_through_and_shows_what_cut_it() {
    let wall = at(Solid::block(), [4.0, 4.0, 1.0], [0.0; 3]).colored([10, 20, 30]);
    let turned = [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]];
    let rod = Solid::cylinder().colored([200, 0, 0]);
    let rod = rod.placed([3.0, 2.0, 2.0], turned, [0.0; 3]);
    let cut = wall.join(&rod, Join::Subtract).unwrap();
    takes(&cut, 16.0 - rod.volume() / 3.0);
    let mesh = cut.into_mesh();
    let red = |v: &&Vertex| v.color == [200, 0, 0, 255];
    assert!(mesh.vertices.iter().filter(red).count() >= ROUND);
    // The wall of the hole faces its middle.
    for v in mesh.vertices.iter().filter(red) {
        assert!(v.position[0] * v.normal[0] + v.position[1] * v.normal[1] < 0.0);
    }
}

#[test]
fn many_balls_and_turned_blocks_stay_closed() {
    let mut all = at(Solid::block(), [6.0, 1.0, 6.0], [0.0; 3]);
    for n in 0..6 {
        let turn = n as f32 * 0.7;
        let (sin, cos) = turn.sin_cos();
        let ball = at(Solid::ball(), [2.0; 3], [2.0 * cos, 0.3, 2.0 * sin]);
        all = all.join(&ball, Join::Union).unwrap();
        let rotation = [[cos, 0.0, sin], [0.0, 1.0, 0.0], [-sin, 0.0, cos]];
        let slot = Solid::block().placed([5.0, 4.0, 0.3], rotation, [0.0; 3]);
        all = all.join(&slot, Join::Subtract).unwrap();
    }
    let volume = all.volume();
    assert!(volume > 10.0 && volume < 60.0, "{volume}");
    assert!(all.faces.len() < 8000, "{}", all.faces.len());
}

#[test]
fn what_touches_nowhere_is_split_and_a_hollow_stays_in_its_body() {
    let wall = at(Solid::block(), [6.0, 2.0, 1.0], [0.0; 3]);
    let gap = at(Solid::block(), [1.0, 3.0, 3.0], [1.0, 0.0, 0.0]);
    let mut halves = wall.join(&gap, Join::Subtract).unwrap().split_whole();
    halves.sort_by(|a, b| a.volume().total_cmp(&b.volume()));
    assert_eq!(halves.len(), 2);
    takes(&halves[0], 3.0);
    takes(&halves[1], 7.0);
    let room = at(Solid::block(), [4.0; 3], [0.0; 3]);
    let hollow = at(Solid::ball(), [2.0; 3], [0.0; 3]);
    let shell = room.join(&hollow, Join::Subtract).unwrap();
    let kernel = at(Solid::block(), [0.5; 3], [0.0; 3]);
    let both = shell.join(&kernel, Join::Union).unwrap();
    let mut bodies = both.split();
    bodies.sort_by(|a, b| a.volume().total_cmp(&b.volume()));
    assert_eq!(bodies.len(), 2);
    takes(&bodies[0], 0.125);
    takes(&bodies[1], 64.0 - hollow.volume());
}

#[test]
fn a_shell_is_not_closed() {
    assert!(Solid::ball().is_closed());
    let mut open = Solid::block();
    open.faces.pop();
    assert!(!open.is_closed());
    assert!(!Solid::default().is_closed());
}

#[test]
fn a_hull_is_the_least_round_its_points() {
    let cube = Solid::block();
    let mut points = cube.corners();
    points.extend([[0.1, 0.2, 0.3], [0.5, 0.0, 0.0], [0.5, 0.5, 0.1]]);
    takes(&Solid::hull_of(points, [255; 3]).unwrap(), 1.0);
    let ball = Solid::ball();
    takes(
        &Solid::hull_of(ball.corners(), [255; 3]).unwrap(),
        ball.volume(),
    );
    let flat = [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0]];
    assert!(Solid::hull_of(flat, [255; 3]).is_none());
}

#[test]
fn a_block_is_swept_along_a_bend() {
    let block = at(Solid::block(), [1.0; 3], [0.0; 3]);
    let through = [[0.0; 3], [4.0, 0.0, 0.0], [4.0, 4.0, 0.0]].map(|to| (LEVEL, to));
    takes(&block.swept(&through).unwrap(), 9.0);
    takes(&block.swept(&through[..1]).unwrap(), 1.0);
    assert!(block.swept(&[]).is_none());
    // As the spring of the public pages: a ball along fifty places.
    let spring: Vec<_> = (0..50)
        .map(|n| {
            let (sin, cos) = (n as f32 * 0.5).sin_cos();
            (LEVEL, [-sin, n as f32 * 0.1, -cos])
        })
        .collect();
    let spring = Solid::ball().swept(&spring).unwrap();
    assert!(spring.is_closed() && spring.volume() > 5.0);
}

#[test]
fn a_block_broken_round_points_fills_the_same_space() {
    let block = at(Solid::block(), [4.0, 2.0, 2.0], [0.0; 3]);
    let ends = [vec![[-1.0, 0.0, 0.0]], vec![[1.0, 0.0, 0.0]]];
    for half in block.broken(&ends).unwrap() {
        takes(&half, 8.0);
    }
    let mut points = Vec::new();
    for n in 0..27 {
        let off = |by: i32| f64::from((n * by) % 7) * 0.06;
        let grid = [n % 3, n / 3 % 3, n / 9].map(|n| f64::from(n) - 1.0);
        points.push([
            grid[0] * 1.3 + off(3),
            grid[1] * 0.7 + off(5),
            grid[2] * 0.7 + off(2),
        ]);
    }
    let few: Vec<Vec<Point>> = points.iter().take(8).map(|at| vec![*at]).collect();
    let mut groups = vec![points[8..].to_vec()];
    groups.extend(few);
    let parts = block.broken(&groups).unwrap();
    let whole: f64 = parts.iter().map(Solid::volume).sum();
    assert!((whole - 16.0).abs() < 1e-2, "{whole}");
    assert!(parts.iter().all(|part| part.is_empty() || part.is_closed()));
}

#[test]
fn a_mesh_that_is_cut_keeps_its_image_and_shading() {
    let mut mesh = Solid::block().into_mesh();
    for vertex in &mut mesh.vertices {
        let [x, y, _] = vertex.position;
        vertex.uv = [x + 0.5, 0.5 - y];
        vertex.color = [((x + 0.5) * 200.0) as u8, 7, 8, 255];
    }
    let turned = [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]];
    let to = [5.0, 0.0, 0.0];
    let solid = Solid::of_mesh(&mesh, [255; 3]).placed([4.0, 2.0, 2.0], turned, to);
    let cutter = at(Solid::block(), [9.0, 9.0, 3.0], [5.0, 0.0, 1.5]);
    let cut = solid.join(&cutter, Join::Subtract).unwrap();
    takes(&cut, 8.0);
    let made = cut.clone().into_own_mesh();
    // It lies along -Z, from 0 to -2, and X in the mesh is -Z here.
    for vertex in &made.vertices {
        let along = 0.5 - f64::from(vertex.position[2] - 1.0) / 4.0;
        if vertex.normal[2] < 0.5 {
            assert!((f64::from(vertex.uv[0]) - along).abs() < 1e-5, "{vertex:?}");
            assert!((f64::from(vertex.color[0]) - along * 200.0).abs() < 1.5);
        } else {
            assert_eq!((vertex.uv, vertex.color), ([0.0; 2], [255; 4]));
        }
    }
    let tinted = cut.colored([255, 0, 51]).without_image().into_own_mesh();
    let of = tinted.vertices.iter().zip(&made.vertices);
    for (tinted, plain) in of.filter(|(_, plain)| plain.normal[2] < 0.5) {
        assert_eq!(tinted.uv, [0.0; 2]);
        assert_eq!(tinted.color, [plain.color[0], 0, 1, 255]);
    }
}

#[test]
fn the_pieces_of_a_face_are_joined_again() {
    let wall = at(Solid::block(), [8.0, 8.0, 1.0], [0.0; 3]);
    let hole = at(Solid::block(), [2.0, 2.0, 3.0], [0.0; 3]);
    let cut = wall.join(&hole, Join::Subtract).unwrap().merged();
    takes(&cut, 60.0);
    // Four faces at the most round the hole on each side, its four walls and the rim.
    assert!(cut.faces.len() <= 16, "{}", cut.faces.len());
    let filled = cut.join(&hole, Join::Union).unwrap();
    takes(&filled.merged(), 60.0 + 12.0);
    // As scripts dig: each cut of what the last one left, read again from its mesh.
    let mut left = at(Solid::block(), [8.0, 4.0, 8.0], [0.0; 3]);
    for n in 0..12 {
        let (sin, cos) = (n as f32).sin_cos();
        let ball = at(Solid::ball(), [2.5; 3], [sin * 3.0, 2.0, cos * 3.0]);
        let mesh = left.join(&ball, Join::Subtract).unwrap().merged();
        let volume = mesh.volume();
        left = Solid::of_painted_mesh(&mesh.into_mesh()).merged();
        assert!((left.volume() - volume).abs() < 0.01);
        assert!(left.is_closed(), "after {n}");
    }
    assert!(left.faces.len() < 6000, "{}", left.faces.len());
}

#[test]
fn what_is_very_large_or_small_is_cut_as_surely() {
    for wide in [0.01, 1.0, 3000.0_f32] {
        let block = at(Solid::block(), [wide; 3], [0.0; 3]);
        let ball = at(Solid::ball(), [wide; 3], [wide / 2.0; 3]);
        let cut = block.join(&ball, Join::Subtract).unwrap().merged();
        let share = cut.volume() / f64::from(wide).powi(3);
        let eighth = Solid::ball().volume() / 8.0;
        assert!((share - (1.0 - eighth)).abs() < 1e-5, "{share} at {wide}");
        assert!(cut.is_closed());
    }
}

#[test]
fn how_far_a_point_is_from_the_surface() {
    let block = Solid::block();
    assert_eq!(block.distance([0.0; 3]), 0.5);
    assert_eq!(block.distance([0.25, 2.5, 0.0]), 2.0);
    assert_eq!(block.distance([3.5, 4.5, 0.0]), 5.0);
    assert_eq!(Solid::default().distance([0.0; 3]), f64::INFINITY);
}
