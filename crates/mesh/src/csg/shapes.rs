//! The shapes of parts, as solids a stud wide.

use super::{Point, Solid};

const WHITE: [u8; 3] = [255; 3];

/// How many flat sides the round of a ball or a cylinder has.
pub(super) const ROUND: usize = 32;

impl Solid {
    /// A hull: the solid with these corners, whose faces are named by them.
    fn hull(corners: &[Point], faces: &[&[usize]]) -> Solid {
        let faces = faces
            .iter()
            .map(|face| face.iter().map(|n| corners[*n]).collect());
        Solid::of_faces(faces, WHITE)
    }

    /// A cube a stud wide about the middle.
    pub fn block() -> Solid {
        Solid::hull(
            &CUBE,
            &[
                &[0, 1, 3, 2],
                &[4, 6, 7, 5],
                &[0, 4, 5, 1],
                &[2, 3, 7, 6],
                &[0, 2, 6, 4],
                &[1, 5, 7, 3],
            ],
        )
    }

    /// The wedge in that cube: its bottom and its back, towards +Z, are whole.
    pub fn wedge() -> Solid {
        Solid::hull(
            &CUBE,
            &[
                &[0, 4, 5, 1],
                &[1, 5, 7, 3],
                &[0, 1, 3],
                &[4, 7, 5],
                &[0, 3, 7, 4],
            ],
        )
    }

    /// The corner wedge in that cube: its bottom is whole, and its peak is over the
    /// corner at +X and -Z.
    pub fn corner_wedge() -> Solid {
        Solid::hull(
            &CUBE,
            &[
                &[0, 4, 5, 1],
                &[4, 6, 5],
                &[0, 6, 4],
                &[0, 1, 6],
                &[1, 5, 6],
            ],
        )
    }

    /// The ball in that cube.
    pub fn ball() -> Solid {
        let bands = ROUND / 2;
        let at = |band: usize, side: usize| {
            let down = std::f64::consts::PI * band as f64 / bands as f64;
            let wide = if band.is_multiple_of(bands) {
                0.0
            } else {
                down.sin()
            };
            let [x, z] = round(side);
            [wide * x / 2.0, down.cos() / 2.0, wide * z / 2.0]
        };
        let mut faces = Vec::new();
        for band in 0..bands {
            for side in 0..ROUND {
                let mut face = Vec::new();
                if band > 0 {
                    face.push(at(band, side));
                }
                face.push(at(band, side + 1));
                face.push(at(band + 1, side + 1));
                if band + 1 < bands {
                    face.push(at(band + 1, side));
                }
                face.dedup();
                faces.push(face);
            }
        }
        Solid::of_faces(faces, WHITE)
    }

    /// The cylinder in that cube, round about X.
    pub fn cylinder() -> Solid {
        let at = |x: f64, side: usize| {
            let [y, z] = round(side);
            [x, y / 2.0, z / 2.0]
        };
        let mut faces: Vec<Vec<Point>> = (0..ROUND)
            .map(|side| {
                vec![
                    at(-0.5, side),
                    at(-0.5, side + 1),
                    at(0.5, side + 1),
                    at(0.5, side),
                ]
            })
            .collect();
        faces.push((0..ROUND).map(|side| at(0.5, side)).collect());
        faces.push((0..ROUND).rev().map(|side| at(-0.5, side)).collect());
        Solid::of_faces(faces, WHITE)
    }
}

/// The corners of a cube, counted by Z, then Y, then X.
const CUBE: [Point; 8] = {
    let h = 0.5;
    [
        [-h, -h, -h],
        [-h, -h, h],
        [-h, h, -h],
        [-h, h, h],
        [h, -h, -h],
        [h, -h, h],
        [h, h, -h],
        [h, h, h],
    ]
};

/// A point on a circle of radius 1, exactly on the axes where it should be.
fn round(side: usize) -> [f64; 2] {
    let quarter = ROUND / 4;
    let turned = std::f64::consts::TAU * (side % quarter) as f64 / ROUND as f64;
    let (x, y) = (turned.cos(), turned.sin());
    match side / quarter % 4 {
        0 => [x, y],
        1 => [-y, x],
        2 => [-x, -y],
        _ => [y, -x],
    }
}
