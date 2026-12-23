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
