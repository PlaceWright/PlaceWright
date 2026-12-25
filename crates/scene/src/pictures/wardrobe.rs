//! What a player may wear of ours in every game: hair, faces, shirts and trousers, made
//! in code. Which piece is which, and what it is called, is in `placewright-players`
//! (`appearance/own.rs`).

use placewright_mesh::{Mesh, Vertex};
use placewright_render::Image;

use super::avatar::{disc, oval, rounded, stroke, Canvas, BROW, INK, MOUTH, TONGUE, WHITE};
use crate::parts::clothing::{Pieces, LEFT, RIGHT, SHEET, TORSO};

/// Every image, with its content name.
pub fn images() -> Vec<(&'static str, Image)> {
    vec![
        ("placewright://avatar/faces/wink", wink()),
        ("placewright://avatar/faces/calm", calm()),
        ("placewright://avatar/faces/grin", grin()),
        ("placewright://avatar/faces/shades", shades()),
        ("placewright://avatar/clothes/shirt-striped", striped()),
        ("placewright://avatar/clothes/shirt-hoodie", hoodie()),
        ("placewright://avatar/clothes/shirt-checked", checked()),
        ("placewright://avatar/clothes/shirt-plain", plain()),
        ("placewright://avatar/clothes/pants-navy", navy()),
        ("placewright://avatar/clothes/pants-jeans", jeans()),
        ("placewright://avatar/clothes/pants-shorts", shorts()),
        ("placewright://avatar/clothes/pants-joggers", joggers()),
    ]
}

/// Every mesh of hair, with its content name.
pub fn hair() -> Vec<(&'static str, Mesh)> {
    vec![
        ("placewright://avatar/hair/short", short()),
        ("placewright://avatar/hair/long", long()),
        ("placewright://avatar/hair/curly", curly()),
        ("placewright://avatar/hair/bun", bun()),
    ]
}

type Rgb = [u8; 3];

/// Two eyes, each an oval of ink with a light in it, and a brow over each.
fn eyes(canvas: &mut Canvas, brow_lift: f32, only: Option<f32>) {
    for side in [-1.0_f32, 1.0] {
        let at = |x: f32, y: f32| [0.5 + side * x, y];
        canvas.paint(BROW, 1.0, |x, y| {
            stroke(x, y, at(0.2, 0.4), at(0.105, 0.4 - brow_lift), 0.013)
        });
        if only.is_some_and(|only| only != side) {
            continue;
        }
        canvas.paint(INK, 1.0, |x, y| oval(x, y, at(0.15, 0.51), [0.043, 0.052]));
        canvas.paint(WHITE, 1.0, |x, y| {
            disc(x, y, [0.5 + side * 0.15 - 0.014, 0.49], 0.014)
        });
    }
}

/// A line that bends down in its middle by `sag`.
fn bow(canvas: &mut Canvas, color: Rgb, middle: [f32; 2], half: f32, sag: f32, wide: f32) {
    const PARTS: usize = 10;
    let at = |n: usize| {
        let share = n as f32 / PARTS as f32 * 2.0 - 1.0;
        [
            middle[0] + half * share,
            middle[1] + sag * (1.0 - share * share),
        ]
    };
    canvas.paint(color, 1.0, |x, y| {
        let parts = (0..PARTS).map(|n| stroke(x, y, at(n), at(n + 1), wide));
        parts.fold(f32::NEG_INFINITY, f32::max)
    });
}

fn wink() -> Image {
    let mut canvas = Canvas::clear();
    eyes(&mut canvas, 0.02, Some(-1.0));
    bow(&mut canvas, INK, [0.65, 0.52], 0.045, -0.025, 0.012);
    bow(&mut canvas, MOUTH, [0.51, 0.68], 0.1, 0.05, 0.014);
    canvas.image()
}

fn calm() -> Image {
    let mut canvas = Canvas::clear();
    eyes(&mut canvas, 0.0, None);
    bow(&mut canvas, MOUTH, [0.5, 0.7], 0.06, 0.015, 0.012);
    canvas.image()
}

fn grin() -> Image {
    let mut canvas = Canvas::clear();
    eyes(&mut canvas, 0.035, None);
    let mouth = |x: f32, y: f32| oval(x, y, [0.5, 0.67], [0.15, 0.14]).min(y - 0.65);
    canvas.paint(MOUTH, 1.0, mouth);
    canvas.paint(TONGUE, 1.0, |x, y| mouth(x, y).min(y - 0.75));
    canvas.paint(WHITE, 1.0, |x, y| mouth(x, y).min(0.69 - y));
    canvas.image()
}

fn shades() -> Image {
    let mut canvas = Canvas::clear();
    canvas.paint(INK, 1.0, |x, y| {
        rounded(x, y, [0.5, 0.46], [0.36, 0.014], 0.01)
    });
    for side in [-1.0, 1.0] {
        let lens = |x: f32, y: f32| rounded(x, y, [0.5 + side * 0.15, 0.51], [0.115, 0.07], 0.045);
        canvas.paint(INK, 1.0, lens);
        canvas.paint([92, 104, 128], 0.8, |x, y| {
            let shine = stroke(
                x,
                y,
                [0.5 + side * 0.15 - 0.05, 0.53],
                [0.5 + side * 0.15 - 0.01, 0.48],
                0.01,
            );
            shine.min(lens(x, y))
        });
    }
    bow(&mut canvas, MOUTH, [0.52, 0.69], 0.08, 0.03, 0.013);
    canvas.image()
}

/// Where on a sheet of clothes a pixel is.
struct Spot {
    /// Of the torso, and not of an arm or a leg.
    torso: bool,
    /// The side, as [`Face::ALL`](placewright_render::Face::ALL) numbers them.
    face: usize,
    /// Across and down that side, from 0 to 1.
    at: [f32; 2],
}

const TOP: usize = 1;
const BACK: usize = 2;
const BOTTOM: usize = 4;
const FRONT: usize = 5;

/// A sheet of clothes, each pixel as `draw` says. What it says nothing of is clear.
fn sheet(draw: impl Fn(&Spot) -> Option<Rgb>) -> Image {
    let limbs: [(bool, &Pieces); 3] = [(true, &TORSO), (false, &RIGHT), (false, &LEFT)];
    Image::from_fn(SHEET[0] as u32, SHEET[1] as u32, |x, y| {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        for (torso, pieces) in limbs {
            for (face, [left, top, wide, high]) in pieces.iter().enumerate() {
                // A pixel more all round, so that no edge of a limb is left bare.
                let at = [(x - left) / wide, (y - top) / high];
                let within = [1.0 / wide, 1.0 / high];
                let is_in = (0..2).all(|n| at[n] > -within[n] && at[n] < 1.0 + within[n]);
                if !is_in {
                    continue;
                }
                let at = at.map(|n| n.clamp(0.0, 1.0));
                return match draw(&Spot { torso, face, at }) {
                    Some([r, g, b]) => [r, g, b, 255],
                    None => [0; 4],
                };
            }
        }
        [0; 4]
    })
}

/// How far down its limb a spot is: its ends are its top and its bottom.
fn down(spot: &Spot) -> f32 {
    match spot.face {
        TOP => 0.0,
        BOTTOM => 1.0,
        _ => spot.at[1],
    }
}

/// Whether a spot is in a round neckline.
fn in_neck(spot: &Spot, deep: f32) -> bool {
    let across = (spot.at[0] - 0.5) / 0.2;
    let deep = if spot.face == FRONT {
        deep
    } else {
        deep * 0.35
    };
    let of_top = spot.face == TOP && across.abs() < 1.0;
    let of_side = [FRONT, BACK].contains(&spot.face) && across.hypot(spot.at[1] / deep) < 1.0;
    spot.torso && (of_top || of_side)
}

fn striped() -> Image {
    sheet(|spot| {
        if in_neck(spot, 0.12) || !spot.torso && down(spot) > 0.45 {
            return None;
        }
        let (cloth, band) = ([38, 140, 150], [240, 236, 220]);
        if !spot.torso {
            let v = down(spot);
            return Some(if (0.41..0.45).contains(&v) {
                [22, 92, 102]
            } else {
                cloth
            });
        }
        let v = down(spot);
        let is_band = (0.32..0.44).contains(&v) || (0.47..0.49).contains(&v);
        Some(if is_band { band } else { cloth })
    })
}

fn hoodie() -> Image {
    sheet(|spot| {
        if in_neck(spot, 0.09) {
            return None;
        }
        let (cloth, dark) = ([176, 58, 52], [138, 42, 40]);
        let ([u, v], low) = (spot.at, down(spot));
        if !spot.torso {
            return (low < 0.86).then_some(if low > 0.8 { dark } else { cloth });
        }
        let middle = (u - 0.5).abs();
        let is_pocket = spot.face == FRONT
            && (0.6..0.86).contains(&v)
            && middle < 0.2 + (v - 0.6) * 0.5
            && !(0.62..0.84).contains(&v) | (middle > 0.18 + (v - 0.6) * 0.5);
        let is_cord =
            spot.face == FRONT && (0.12..0.34).contains(&v) && (middle - 0.09).abs() < 0.012;
        let is_hood = spot.face == BACK && oval(u, v, [0.5, 0.0], [0.34, 0.3]) > 0.0;
        Some(if is_cord {
            [240, 236, 228]
        } else if is_pocket || is_hood || low > 0.94 {
            dark
        } else {
            cloth
        })
    })
}

fn checked() -> Image {
    sheet(|spot| {
        if in_neck(spot, 0.15) {
            return None;
        }
        let low = down(spot);
        if !spot.torso && low > 0.86 {
            return None;
        }
        // Squares as wide as they are high on the torso and the arms alike.
        let wide = match (spot.torso, spot.face) {
            (true, FRONT | BACK | TOP | BOTTOM) => 128.0,
            _ => 64.0,
        };
        let high = if [TOP, BOTTOM].contains(&spot.face) {
            64.0
        } else {
            128.0
        };
        let line = |n: f32| (n / 16.0).rem_euclid(2.0) < 1.0;
        let across = line(spot.at[0] * wide);
        let along = line(spot.at[1] * high);
        let is_buttons = spot.torso && spot.face == FRONT && (spot.at[0] - 0.5).abs() < 0.012;
        Some(match (across, along) {
            _ if is_buttons => [232, 226, 210],
            (true, true) => [44, 84, 60],
            (false, false) => [226, 222, 206],
            _ => [112, 146, 118],
        })
    })
}

fn plain() -> Image {
    sheet(|spot| {
        if in_neck(spot, 0.12) || !spot.torso && down(spot) > 0.4 {
            return None;
        }
        Some([54, 56, 64])
    })
}

/// Trousers of a colour down to `length` of the leg, with a belt and, under bare skin,
/// shoes.
fn trousers(cloth: Rgb, belt: Rgb, shoes: Rgb, length: f32, seam: Option<Rgb>) -> Image {
    sheet(|spot| {
        let v = down(spot);
        if spot.torso {
            // What a shirt leaves of the hips.
            return match v {
                v if v > 0.86 => Some(cloth),
                v if v > 0.79 => Some(belt),
                _ => None,
            };
        }
        if v > 0.88 {
            let sole = v > 0.97;
            return Some(if sole { [232, 228, 216] } else { shoes });
        }
        let side = [0, 3].contains(&spot.face) && (spot.at[0] - 0.5).abs() < 0.05;
        let cloth = seam.filter(|_| side).unwrap_or(cloth);
        (v < length).then_some(cloth)
    })
}

fn navy() -> Image {
    trousers([52, 58, 78], [62, 44, 34], [64, 46, 38], 1.0, None)
}

fn jeans() -> Image {
    let seam = Some([64, 92, 140]);
    trousers([78, 110, 160], [92, 64, 44], [236, 234, 228], 1.0, seam)
}

fn shorts() -> Image {
    trousers([188, 158, 112], [120, 96, 66], [70, 74, 84], 0.42, None)
}

fn joggers() -> Image {
    let seam = Some([236, 236, 236]);
    trousers([72, 74, 80], [56, 58, 64], [200, 60, 54], 1.0, seam)
}

/// Corners of a shell round the head and down it.
const ROUND: usize = 40;
const LONG: usize = 14;

/// Half of the head, as the default rig has it, and how far hair stands off it.
const HEAD: [f32; 3] = [0.58, 0.591, 0.581];
const THICK: f32 = 0.09;

/// A shell of hair over the head, its middle that of the head: `low` says how far down it
/// hangs at a turn, 0 being the face and half a turn the back of the head, and `bulge`
/// how much further out it stands there.
fn shell(low: impl Fn(f32) -> f32, bulge: impl Fn(f32, f32) -> f32) -> Mesh {
    let point = |column: usize, row: usize, thick: f32| {
        let turn = (column % ROUND) as f32 / ROUND as f32;
        let share = row as f32 / (LONG - 1) as f32;
        let end = low(turn);
        let top = HEAD[1] + thick;
        // Over the rounded top of the head, then straight down its side.
        let bend = 0.35;
        let (out, y) = if share < bend {
            let angle = share / bend * std::f32::consts::FRAC_PI_2;
            (angle.sin(), top - 0.42 * (1.0 - angle.cos()))
        } else {
            let along = (share - bend) / (1.0 - bend);
            (1.0, top - 0.42 + (end - (top - 0.42)) * along)
        };
        // The crown is flatter than a ball.
        let wide = out.powf(0.7) * (1.0 + bulge(turn, share));
        let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
        [
            sin * (HEAD[0] + thick) * wide,
            y,
            -cos * (HEAD[2] + thick) * wide,
        ]
    };
    let mut mesh = Mesh::default();
    for (thick, outward) in [(THICK, true), (0.012, false)] {
        let first = mesh.vertices.len();
        for row in 0..LONG {
            for column in 0..=ROUND {
                mesh.vertices.push(Vertex {
                    position: point(column, row, thick),
                    normal: [0.0; 3],
                    uv: [column as f32 / ROUND as f32, row as f32 / (LONG - 1) as f32],
                    color: [255; 4],
                });
            }
        }
        side(&mut mesh, first, outward);
    }
    // The rim, from the outside to the inside.
    let last = (LONG - 1) * (ROUND + 1);
    let inside = LONG * (ROUND + 1);
    for column in 0..ROUND {
        let (a, b) = (last + column, last + column + 1);
        let (c, d) = (a + inside, b + inside);
        let quad = [[a, b, d], [a, d, c]];
        mesh.triangles.extend(quad.map(|t| t.map(|n| n as u32)));
    }
    face_out(&mut mesh);
    mesh
}

/// The triangles of a grid of points, seen from outside or from within.
fn side(mesh: &mut Mesh, first: usize, outward: bool) {
    for row in 0..LONG - 1 {
        for column in 0..ROUND {
            let a = first + row * (ROUND + 1) + column;
            let (b, c) = (a + 1, a + ROUND + 1);
            for [x, y, z] in [[a, c, c + 1], [a, c + 1, b]] {
                let corners = if outward { [x, z, y] } else { [x, y, z] };
                mesh.triangles.push(corners.map(|n| n as u32));
            }
        }
    }
}

/// Gives each point the way its triangles face, points at one place on one side alike.
fn face_out(mesh: &mut Mesh) {
    type Key = ([i32; 3], bool);
    let mut sums: std::collections::HashMap<Key, [f32; 3]> = std::collections::HashMap::new();
    let within = mesh.vertices.len() / 2;
    let key = |n: usize, at: [f32; 3]| (at.map(|v| (v * 2000.0).round() as i32), n >= within);
    for triangle in &mesh.triangles {
        let at = triangle.map(|n| mesh.vertices[n as usize].position);
        let edge = |n: usize| [0, 1, 2].map(|axis| at[n][axis] - at[0][axis]);
        let ([a, b, c], [d, e, f]) = (edge(1), edge(2));
        let way = [b * f - c * e, c * d - a * f, a * e - b * d];
        for (corner, place) in triangle.iter().zip(at) {
            let sum = sums.entry(key(*corner as usize, place)).or_default();
            for axis in 0..3 {
                sum[axis] += way[axis];
            }
        }
    }
    for (n, vertex) in mesh.vertices.iter_mut().enumerate() {
        let sum = sums.get(&key(n, vertex.position)).copied();
        let sum = sum.unwrap_or([0.0, 1.0, 0.0]);
        let long = sum.iter().map(|n| n * n).sum::<f32>().sqrt();
        if long > 1e-12 {
            vertex.normal = sum.map(|n| n / long);
        } else {
            vertex.normal = [0.0, 1.0, 0.0];
        }
    }
}

/// How much of the way from the face to the back of the head a turn is.
fn back(turn: f32) -> f32 {
    1.0 - (2.0 * turn - 1.0).abs()
}

/// From `face` over the brow to `side` beside and behind it, soon after the temple.
fn hangs(turn: f32, face: f32, side: f32) -> f32 {
    let share = ((back(turn) - 0.27) / 0.1).clamp(0.0, 1.0);
    face + (side - face) * share * share * (3.0 - 2.0 * share)
}

/// Locks that end a little higher and lower.
fn locks(turn: f32, count: f32, deep: f32) -> f32 {
    deep * (turn * count * std::f32::consts::TAU).cos()
}

fn short() -> Mesh {
    shell(
        |turn| hangs(turn, 0.3, -0.12) + locks(turn, 9.0, 0.045),
        |turn, share| locks(turn, 9.0, 0.02) * share,
    )
}

fn long() -> Mesh {
    shell(
        |turn| hangs(turn, 0.32, -0.95) + locks(turn, 8.0, 0.05),
        |turn, share| 0.02 + locks(turn, 8.0, 0.025) * share,
    )
}

fn curly() -> Mesh {
    shell(
        |turn| hangs(turn, 0.27, -0.3) + locks(turn, 10.0, 0.04),
        |turn, share| {
            let curls = locks(turn, 10.0, 1.0) * (share * 28.0).cos();
            0.13 + 0.05 * curls * share.min(0.3) / 0.3
        },
    )
}

/// Short hair with a knot on top.
fn bun() -> Mesh {
    let mut mesh = shell(
        |turn| hangs(turn, 0.36, -0.2),
        |turn, share| locks(turn, 12.0, 0.012) * share,
    );
    const RINGS: usize = 10;
    const SIDES: usize = 18;
    let first = mesh.vertices.len() as u32;
    for ring in 0..=RINGS {
        let up = ring as f32 / RINGS as f32 * std::f32::consts::PI;
        for side in 0..=SIDES {
            let turn = (side % SIDES) as f32 / SIDES as f32 * std::f32::consts::TAU;
            let normal = [up.sin() * turn.sin(), up.cos(), -up.sin() * turn.cos()];
            mesh.vertices.push(Vertex {
                position: [
                    normal[0] * 0.27,
                    HEAD[1] + 0.22 + normal[1] * 0.23,
                    0.12 + normal[2] * 0.27,
                ],
                normal,
                uv: [side as f32 / SIDES as f32, ring as f32 / RINGS as f32],
                color: [255; 4],
            });
        }
    }
    for ring in 0..RINGS as u32 {
        for side in 0..SIDES as u32 {
            let a = first + ring * (SIDES as u32 + 1) + side;
            let (b, c) = (a + 1, a + SIDES as u32 + 1);
            mesh.triangles.extend([[a, c + 1, c], [a, b, c + 1]]);
        }
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hair_is_over_the_head_and_off_the_face() {
        for (name, mesh) in hair() {
            let (low, high) = mesh.bounds();
            assert!(high[1] > HEAD[1] && high[1] < 1.2, "{name}: {high:?}");
            assert!(low[1] > -1.1, "{name}: {low:?}");
            for vertex in &mesh.vertices {
                let [x, y, z] = vertex.position;
                // The face is the front of the head, below its brow.
                let on_face = z < -0.4 && x.abs() < 0.3 && y < 0.1;
                assert!(!on_face, "{name}: {:?}", vertex.position);
            }
            // The outside faces out: most of what it shows points away from the middle.
            let outward = mesh.triangles.iter().filter(|triangle| {
                let of = triangle.map(|n| &mesh.vertices[n as usize]);
                let dot = |v: &Vertex| (0..3).map(|n| v.position[n] * v.normal[n]).sum::<f32>();
                of.iter().map(|v| dot(v)).sum::<f32>() > 0.0
            });
            let share = outward.count() as f32 / mesh.triangles.len() as f32;
            assert!((0.4..0.8).contains(&share), "{name}: {share}");
        }
    }

    #[test]
    fn a_sheet_of_clothes_covers_what_it_should() {
        let at = |image: &Image, [left, top, wide, high]: [f32; 4], [u, v]: [f32; 2]| {
            image.pixel((left + wide * u) as u32, (top + high * v) as u32)[3]
        };
        let (shirt, shorts) = (plain(), shorts());
        assert_eq!((shirt.width(), shirt.height()), (585, 559));
        // The chest and the shoulder, and not the hand.
        assert_eq!(at(&shirt, TORSO[FRONT], [0.5, 0.6]), 255);
        assert_eq!(at(&shirt, LEFT[FRONT], [0.5, 0.2]), 255);
        assert_eq!(at(&shirt, LEFT[FRONT], [0.5, 0.9]), 0);
        // The thigh and the shoe, and not the shin.
        assert_eq!(at(&shorts, RIGHT[BACK], [0.5, 0.2]), 255);
        assert_eq!(at(&shorts, RIGHT[BACK], [0.5, 0.6]), 0);
        assert_eq!(at(&shorts, RIGHT[BACK], [0.5, 0.95]), 255);
    }

    #[test]
    fn a_face_shows_the_skin_round_it() {
        for (name, image) in images().iter().take(4) {
            assert_eq!(image.pixel(0, 0)[3], 0, "{name}");
            let solid = (0..256 * 256)
                .filter(|n| image.pixel(n % 256, n / 256)[3] == 255)
                .count();
            assert!(solid > 800, "{name}: {solid}");
        }
    }
}
