//! What a mesh encloses: how much, where its middle is and how it is spread.
//!
//! As measured in Studio, a part made from a mesh weighs what the mesh itself encloses,
//! whatever it collides as. The mesh is taken as the pyramids from the middle of its
//! surface to each of its triangles, those that face away from it counted and those
//! that face it taken off, so one with a hole in it has a volume too. A mesh weighs no
//! more than its box, and one that encloses nothing a twentieth of it.
//!
//! A place file may keep what Studio worked out for a part when it was made, which an
//! old union's solid no longer is. Studio goes by that, and so does this.

use placewright_core::Reader;
use rapier3d::math::{Matrix, Vector};
use rapier3d::prelude::MassProperties;

/// The share of its box that a mesh which encloses nothing weighs.
const HOLLOW: f64 = 0.05;

/// The volume of the box from -1 to 1.
const WHOLE: f64 = 8.0;

type Triple = [f64; 3];

/// What a mesh encloses, its box stretched to be from -1 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bulk {
    volume: f64,
    middle: Triple,
    /// The mean of the products of how far it is from the middle along each two axes.
    spread: [Triple; 3],
}

impl Bulk {
    /// Of a mesh whose corners are `corners` in the box from -1 to 1, and `half` of that
    /// box's size in the mesh's own scale, which says how large its triangles are. `None`
    /// for one whose sides do not make a solid, as many loose sheets do not.
    pub(crate) fn of(corners: &[Vector], triangles: &[[u32; 3]], half: [f32; 3]) -> Option<Bulk> {
        if triangles.is_empty() {
            return None;
        }
        let sides: Option<Vec<[Triple; 3]>> = triangles
            .iter()
            .map(|triangle| {
                let [a, b, c] = triangle.map(|n| corners.get(n as usize));
                Some([a?, b?, c?].map(|p| [p.x, p.y, p.z].map(f64::from)))
            })
            .collect();
        Bulk::enclosed(&sides?, half.map(f64::from))
    }

    /// What the file of a part made from a mesh says of it, at the size it was made.
    pub(crate) fn stored(part: Reader<'_>) -> Option<Bulk> {
        let triple = |name: &str| part.finite_vector(name).map(|v| v.map(f64::from));
        // The class's own default is a volume too, of no part.
        part.stored("UnscaledVolume")?;
        let volume = f64::from(part.number("UnscaledVolume", 0.0));
        let half = triple("InitialSize")?.map(|n| n / 2.0);
        if !(volume.is_finite() && volume > 0.0) || half.iter().any(|n| *n <= 0.0) {
            return None;
        }
        let middle = triple("UnscaledCofm")?;
        let about = triple("UnscaledVolInertiaDiags")?;
        let [xy, xz, yz] = triple("UnscaledVolInertiaOffDiags")?;
        let all = (about[0] + about[1] + about[2]) / 2.0;
        let turned = [[0.0, xy, xz], [xy, 0.0, yz], [xz, yz, 0.0]];
        let spread = [0, 1, 2].map(|n| {
            each(|m| {
                let own = if n == m {
                    all - about[n]
                } else {
                    -turned[n][m]
                };
                own / volume / (half[n] * half[m])
            })
        });
        let bulk = Bulk {
            volume: volume / (half[0] * half[1] * half[2]),
            middle: each(|n| middle[n] / half[n]),
            spread,
        };
        bulk.is_sound().then_some(bulk)
    }

    /// Whether its middle is in its box, as it is not when the holes and folds of a mesh
    /// make no solid.
    fn is_sound(&self) -> bool {
        (0..3).all(|n| self.middle[n].abs() <= 1.0 && self.spread[n][n] >= 0.0)
    }

    const NOTHING: Bulk = Bulk {
        volume: WHOLE * HOLLOW,
        middle: [0.0; 3],
        spread: [
            [1.0 / 3.0, 0.0, 0.0],
            [0.0, 1.0 / 3.0, 0.0],
            [0.0, 0.0, 1.0 / 3.0],
        ],
    };

    fn enclosed(sides: &[[Triple; 3]], half: Triple) -> Option<Bulk> {
        let (mut surface, mut from) = (0.0, [0.0; 3]);
        for side in sides {
            let [a, b, c] = side.map(|p| each(|n| p[n] * half[n]));
            let across = cross(less(b, a), less(c, a));
            let area = dot(across, across).sqrt();
            surface += area;
            from = each(|n| from[n] + area * (side[0][n] + side[1][n] + side[2][n]) / 3.0);
        }
        if surface <= 0.0 {
            return Some(Bulk::NOTHING);
        }
        let from = from.map(|n| n / surface);
        let (mut volume, mut moment, mut products) = (0.0, [0.0; 3], [[0.0; 3]; 3]);
        for side in sides {
            let [a, b, c] = side.map(|p| less(p, from));
            let own = dot(a, cross(b, c)) / 6.0;
            let sum: Triple = each(|n| a[n] + b[n] + c[n]);
            volume += own;
            moment = each(|n| moment[n] + own * sum[n] / 4.0);
            for (n, row) in products.iter_mut().enumerate() {
                for (m, product) in row.iter_mut().enumerate() {
                    *product +=
                        own * (a[n] * a[m] + b[n] * b[m] + c[n] * c[m] + sum[n] * sum[m]) / 20.0;
                }
            }
        }
        if volume.abs() < WHOLE * 1e-5 {
            return Some(Bulk::NOTHING);
        }
        let off = moment.map(|n| n / volume);
        let bulk = Bulk {
            volume: volume.abs().min(WHOLE),
            middle: each(|n| from[n] + off[n]),
            spread: [0, 1, 2].map(|n| each(|m| products[n][m] / volume - off[n] * off[m])),
        };
        bulk.is_sound().then_some(bulk)
    }

    /// Moves it by a share of half the box.
    pub(crate) fn shift(&mut self, by: [f32; 3]) {
        self.middle = each(|n| self.middle[n] + f64::from(by[n]));
    }

    /// The mass of it at a density, its box stretched to half extents.
    pub(crate) fn mass(&self, half: [f32; 3], density: f32) -> MassProperties {
        let half = half.map(f64::from);
        let mass = self.volume * half[0] * half[1] * half[2] * f64::from(density);
        let spread = |n: usize, m: usize| mass * self.spread[n][m] * half[n] * half[m];
        let all = spread(0, 0) + spread(1, 1) + spread(2, 2);
        let column = |n: usize| {
            let turn = |m: usize| if n == m { all } else { 0.0 } - spread(n, m);
            Vector::from([0, 1, 2].map(|m| turn(m) as f32))
        };
        let middle = [0, 1, 2].map(|n| (self.middle[n] * half[n]) as f32);
        let inertia = Matrix::from_cols(column(0), column(1), column(2));
        MassProperties::with_inertia_matrix(Vector::from(middle), mass as f32, inertia)
    }
}

fn each(of: impl Fn(usize) -> f64) -> Triple {
    [of(0), of(1), of(2)]
}

fn less(a: Triple, b: Triple) -> Triple {
    each(|n| a[n] - b[n])
}

fn dot(a: Triple, b: Triple) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Triple, b: Triple) -> Triple {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use placewright_core::{DataModel, Value};

    use super::*;

    /// The numbers of a mesh in a place that Studio saved.
    #[test]
    fn a_part_weighs_what_its_file_says() {
        let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
        let part = model.create("MeshPart").unwrap();
        assert_eq!(Bulk::stored(model.read(part)), None);
        let size = [1.070_707_8, 5.409_778, 39.041_83];
        for (name, value) in [
            ("InitialSize", size),
            (
                "UnscaledCofm",
                [-0.006_690_777_4, 0.151_376_3, -1.801_997_4],
            ),
            (
                "UnscaledVolInertiaDiags",
                [10_137.733, 10_082.094, 65.786_1],
            ),
            (
                "UnscaledVolInertiaOffDiags",
                [0.042_649_83, -0.630_732_8, 536.222_2],
            ),
        ] {
            model
                .set_unchecked(part, name, Value::Vector3(value))
                .unwrap();
        }
        assert_eq!(Bulk::stored(model.read(part)), None);
        let volume = |model: &mut DataModel, volume| {
            let value = Value::Number(f64::from(volume));
            model.set_unchecked(part, "UnscaledVolume", value).unwrap();
            Bulk::stored(model.read(part))
        };
        // Studio writes this where it has worked nothing out.
        assert_eq!(volume(&mut model, f32::NAN), None);
        let bulk = volume(&mut model, 71.342_67).unwrap();
        let same = bulk.mass(size.map(|n| n / 2.0), 2.0);
        assert!((same.mass() / 142.685_33 - 1.0).abs() < 1e-4);
        assert!((same.local_com - Vector::new(-0.00669, 0.15138, -1.802)).length() < 1e-3);
        let turns = same.reconstruct_inertia_matrix();
        let wanted = [
            [10_137.733, 0.042_65, -0.630_73],
            [0.042_65, 10_082.094, 536.222],
            [-0.630_73, 536.222, 65.786],
        ];
        for (n, row) in wanted.iter().enumerate() {
            for (m, wanted) in row.iter().enumerate() {
                assert!((turns.col(n)[m] / 2.0 - wanted).abs() < 0.1, "{turns:?}");
            }
        }
        // Half as large each way, an eighth of it.
        let small = bulk.mass(size.map(|n| n / 4.0), 1.0);
        assert!((small.mass() / 8.917_83 - 1.0).abs() < 1e-4);
        assert!((small.local_com.z + 0.901).abs() < 1e-3);
    }
}
