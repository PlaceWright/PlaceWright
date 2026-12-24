//! The geometry of a camera: which way a pixel looks, and where a point is seen.

use placewright_core::value::vector::{add, length, scale};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Projection {
    /// How far up it sees at one stud away.
    Perspective(f32),
    /// How far up it sees, in studs.
    Orthographic(f32),
}

/// A camera's place, its picture's size and what it takes in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lens {
    pub cframe: CFrame,
    /// In pixels.
    pub size: [f32; 2],
    projection: Projection,
    /// How many times as much it takes in across and up as it would were its pixels square.
    takes_in: [f32; 2],
}

/// The half of an orthographic picture's height, in studs, from the length of the axis
/// that `OrthographicMode` names.
fn half_height(mode: u32, long: f32, [wide, high]: [f32; 2]) -> f32 {
    let [wide, high] = [wide.max(1.0), high.max(1.0)];
    let axis = match mode {
        1 => wide,
        2 => wide.hypot(high),
        3 => wide.max(high),
        _ => high,
    };
    long * high / axis / 2.0
}

/// What `ViewStretch` makes a camera take in: things look that many times as long along the
/// axis that nothing else sets, so it takes in as much less of it. The axis is across,
/// but for the two orthographic modes whose size is that across.
fn stretched(stretch: f32, orthographic: Option<u32>, [wide, high]: [f32; 2]) -> [f32; 2] {
    let takes_in = 1.0 / stretch.clamp(0.5, 2.0);
    let upright = match orthographic {
        Some(1) => true,
        Some(3) => wide > high,
        _ => false,
    };
    if upright {
        [1.0, takes_in]
    } else {
        [takes_in, 1.0]
    }
}

impl Lens {
    /// A camera's lens. `roll` is what `SetRoll` turned it by.
    pub fn of(model: &DataModel, camera: InstanceId, roll: f32) -> Lens {
        let of = model.read(camera);
        let cframe = of.cframe("CFrame").unwrap_or(CFrame::IDENTITY);
        let size = of.pair("ViewportSize").unwrap_or([1.0; 2]);
        let turned = CFrame::from_axis_angle([0.0, 0.0, 1.0], f64::from(roll));
        let mode = (of.item("ProjectionType", 0) == 1).then(|| of.item("OrthographicMode", 0));
        let takes_in = stretched(of.number("ViewStretch", 1.0), mode, size);
        let projection = if let Some(mode) = mode {
            let long = of.number("OrthographicSize", 35.0).max(0.01);
            Projection::Orthographic(half_height(mode, long, size))
        } else {
            let angle = of.number("FieldOfView", 70.0).clamp(1.0, 120.0);
            Projection::Perspective((angle / 2.0).to_radians().tan())
        };
        Lens {
            cframe: if roll == 0.0 {
                cframe
            } else {
                cframe.times(&turned)
            },
            size,
            projection,
            takes_in,
        }
    }

    /// Half of what it takes in across and up, from half of what it would up.
    fn half_size(&self, half: f32) -> [f32; 2] {
        let aspect = self.size[0].max(1e-3) / self.size[1].max(1e-3);
        [half * aspect * self.takes_in[0], half * self.takes_in[1]]
    }

    /// How many studs a pixel is up and down where a point in the world is.
    pub fn pixel_at(&self, point: [f32; 3]) -> f32 {
        let half = match self.projection {
            Projection::Perspective(half) => half * -self.cframe.point_to_object(point)[2],
            Projection::Orthographic(half) => half,
        };
        2.0 * self.half_size(half)[1] / self.size[1].max(1e-3)
    }

    /// Where a line through a pixel starts, `depth` studs from the camera, and its
    /// direction, of length 1.
    pub fn ray(&self, pixel: [f32; 2], depth: f32) -> ([f32; 3], [f32; 3]) {
        // From -1 to 1, right and up.
        let across = 2.0 * pixel[0] / self.size[0].max(1e-3) - 1.0;
        let up = 1.0 - 2.0 * pixel[1] / self.size[1].max(1e-3);
        match self.projection {
            Projection::Perspective(half) => {
                let [wide, high] = self.half_size(half);
                let own = [across * wide, up * high, -1.0];
                let long = length(own);
                let direction = self.cframe.vector_to_world(own.map(|n| n / long));
                (
                    add(self.cframe.position, scale(direction, depth)),
                    direction,
                )
            }
            Projection::Orthographic(half) => {
                let [wide, high] = self.half_size(half);
                let own = [across * wide, up * high, -depth];
                (self.cframe.point_to_world(own), self.cframe.look_vector())
            }
        }
    }

    /// The pixel a point is seen at, how far it is in front of the camera, and whether it
    /// is in the picture.
    pub fn project(&self, point: [f32; 3]) -> ([f32; 2], f32, bool) {
        let [x, y, z] = self.cframe.point_to_object(point);
        let depth = -z;
        let half = match self.projection {
            // Behind the camera the picture is upside down, and the edge is no divisor.
            Projection::Perspective(half) if depth.abs() < 1e-5 => half * 1e-5,
            Projection::Perspective(half) => half * depth,
            Projection::Orthographic(half) => half,
        };
        let [wide, high] = self.half_size(half);
        let across = x / wide;
        let up = y / high;
        let pixel = [
            (across + 1.0) / 2.0 * self.size[0],
            (1.0 - up) / 2.0 * self.size[1],
        ];
        let inside = depth > 0.0
            && pixel[0] >= 0.0
            && pixel[0] <= self.size[0]
            && pixel[1] >= 0.0
            && pixel[1] <= self.size[1];
        (pixel, depth, inside)
    }

    /// Where to stand, looking the same way, to have a box in the picture whole.
    pub fn fitting(&self, middle: &CFrame, size: [f32; 3]) -> [f32; 3] {
        let half = match self.projection {
            Projection::Perspective(half) => half,
            Projection::Orthographic(_) => f32::INFINITY,
        };
        let [wide, high] = self.half_size(half);
        let mut away = 0.0_f32;
        for corner in 0..8 {
            let sign = |axis: usize| if corner >> axis & 1 == 0 { -0.5 } else { 0.5 };
            let own = [0, 1, 2].map(|axis| size[axis] * sign(axis));
            let seen = self.cframe.vector_to_object(middle.vector_to_world(own));
            away = away
                .max(seen[2] + seen[0].abs() / wide)
                .max(seen[2] + seen[1].abs() / high);
        }
        if half.is_infinite() {
            // Its size does not follow from where it stands: only the box is before it.
            away += 1.0;
        }
        add(middle.position, scale(self.cframe.back_vector(), away))
    }

    /// Its angle up and down, in degrees, or half its height in studs if it is
    /// orthographic; and how many times as much it takes in across and up for being
    /// stretched.
    pub fn drawn(&self) -> (Option<f32>, Option<f32>, [f32; 2]) {
        let (angle, half) = match self.projection {
            Projection::Perspective(half) => (Some(2.0 * half.atan().to_degrees()), None),
            Projection::Orthographic(half) => (None, Some(half)),
        };
        (angle, half, self.takes_in)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lens(projection: Projection) -> Lens {
        Lens {
            cframe: CFrame::look_at([3.0, 4.0, 5.0], [0.0, 1.0, -9.0], [0.0, 1.0, 0.0]),
            size: [800.0, 600.0],
            projection,
            takes_in: [0.5, 1.0],
        }
    }

    #[test]
    fn a_point_on_the_line_through_a_pixel_is_seen_at_that_pixel() {
        for projection in [Projection::Perspective(0.7), Projection::Orthographic(20.0)] {
            let lens = lens(projection);
            let (from, direction) = lens.ray([200.0, 450.0], 2.0);
            let ([x, y], depth, inside) = lens.project(add(from, scale(direction, 30.0)));
            assert!(
                (x - 200.0).abs() < 0.05 && (y - 450.0).abs() < 0.05,
                "{x} {y}"
            );
            assert!(depth > 20.0 && inside);
            assert!(!lens.project(add(from, scale(direction, -90.0))).2);
        }
    }

    #[test]
    fn a_box_it_was_moved_for_is_whole_in_the_picture() {
        let mut lens = lens(Projection::Perspective(0.7));
        let middle = CFrame::from_position([50.0, 0.0, 0.0]);
        let size = [10.0, 4.0, 30.0];
        lens.cframe.position = lens.fitting(&middle, size);
        let mut touches = false;
        for corner in 0..8 {
            let own = [0, 1, 2].map(|axis| size[axis] * (((corner >> axis) & 1) as f32 - 0.5));
            let ([x, y], ..) = lens.project(middle.point_to_world(own));
            assert!((-0.5..=800.5).contains(&x) && (-0.5..=600.5).contains(&y));
            touches |= !(1.0..=799.0).contains(&x) || !(1.0..=599.0).contains(&y);
        }
        assert!(touches);
    }

    #[test]
    fn a_stretch_is_along_the_axis_nothing_else_sets() {
        let (wide, tall) = ([800.0, 600.0], [600.0, 800.0]);
        assert_eq!(stretched(2.0, None, wide), [0.5, 1.0]);
        assert_eq!(stretched(9.0, Some(0), wide), [0.5, 1.0]);
        assert_eq!(stretched(0.5, Some(1), wide), [1.0, 2.0]);
        assert_eq!(stretched(0.5, Some(2), wide), [2.0, 1.0]);
        assert_eq!(stretched(0.5, Some(3), wide), [1.0, 2.0]);
        assert_eq!(stretched(0.5, Some(3), tall), [2.0, 1.0]);
    }

    #[test]
    fn an_orthographic_picture_spans_what_its_mode_says() {
        assert_eq!(half_height(0, 40.0, [800.0, 600.0]), 20.0);
        assert_eq!(half_height(1, 40.0, [800.0, 600.0]), 15.0);
        assert_eq!(half_height(2, 40.0, [800.0, 600.0]), 12.0);
        assert_eq!(half_height(3, 40.0, [600.0, 800.0]), 20.0);
    }
}
