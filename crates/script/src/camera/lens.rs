//! The geometry of a camera: which way a pixel looks, and where a point is seen.

use placewright_core::value::vector::{add, length, scale};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId};

/// How far behind an orthographic camera the lens that draws it is, in studs. The
/// renderer has one kind of lens, so such a camera is drawn from far away through a long
/// one, which is nearly the same. Further would be nearer to the same, but nothing past
/// 520 studs has a shadow.
const FAR_BACK: f32 = 400.0;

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

impl Lens {
    /// A camera's lens. `roll` is what `SetRoll` turned it by.
    pub fn of(model: &DataModel, camera: InstanceId, roll: f32) -> Lens {
        let of = model.read(camera);
        let cframe = of.cframe("CFrame").unwrap_or(CFrame::IDENTITY);
        let size = of.pair("ViewportSize").unwrap_or([1.0; 2]);
        let turned = CFrame::from_axis_angle([0.0, 0.0, 1.0], f64::from(roll));
        let projection = if of.item("ProjectionType", 0) == 1 {
            let long = of.number("OrthographicSize", 35.0).max(0.01);
            Projection::Orthographic(half_height(of.item("OrthographicMode", 0), long, size))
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
        }
    }

    fn aspect(&self) -> f32 {
        self.size[0].max(1e-3) / self.size[1].max(1e-3)
    }

    /// Where a line through a pixel starts, `depth` studs from the camera, and its
    /// direction, of length 1.
    pub fn ray(&self, pixel: [f32; 2], depth: f32) -> ([f32; 3], [f32; 3]) {
        // From -1 to 1, right and up.
        let across = 2.0 * pixel[0] / self.size[0].max(1e-3) - 1.0;
        let up = 1.0 - 2.0 * pixel[1] / self.size[1].max(1e-3);
        match self.projection {
            Projection::Perspective(half) => {
                let own = [across * half * self.aspect(), up * half, -1.0];
                let long = length(own);
                let direction = self.cframe.vector_to_world(own.map(|n| n / long));
                (
                    add(self.cframe.position, scale(direction, depth)),
                    direction,
                )
            }
            Projection::Orthographic(half) => {
                let own = [across * half * self.aspect(), up * half, -depth];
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
        let across = x / (half * self.aspect());
        let up = y / half;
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
        let mut away = 0.0_f32;
        for corner in 0..8 {
            let sign = |axis: usize| if corner >> axis & 1 == 0 { -0.5 } else { 0.5 };
            let own = [0, 1, 2].map(|axis| size[axis] * sign(axis));
            let seen = self.cframe.vector_to_object(middle.vector_to_world(own));
            away = away
                .max(seen[2] + seen[0].abs() / (half * self.aspect()))
                .max(seen[2] + seen[1].abs() / half);
        }
        if half.is_infinite() {
            // Its size does not follow from where it stands: only the box is before it.
            away += 1.0;
        }
        add(middle.position, scale(self.cframe.back_vector(), away))
    }

    /// How far behind the camera the lens that draws it is.
    pub fn back(&self) -> f32 {
        match self.projection {
            Projection::Perspective(_) => 0.0,
            Projection::Orthographic(_) => FAR_BACK,
        }
    }

    /// The place and the angle up and down, in degrees, of the lens that draws it.
    pub fn drawn(&self) -> (CFrame, f32) {
        match self.projection {
            Projection::Perspective(half) => (self.cframe, 2.0 * half.atan().to_degrees()),
            Projection::Orthographic(half) => {
                let mut at = self.cframe;
                at.position = add(at.position, scale(at.back_vector(), FAR_BACK));
                (at, 2.0 * (half / FAR_BACK).atan().to_degrees())
            }
        }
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
    fn an_orthographic_picture_spans_what_its_mode_says() {
        assert_eq!(half_height(0, 40.0, [800.0, 600.0]), 20.0);
        assert_eq!(half_height(1, 40.0, [800.0, 600.0]), 15.0);
        assert_eq!(half_height(2, 40.0, [800.0, 600.0]), 12.0);
        assert_eq!(half_height(3, 40.0, [600.0, 800.0]), 20.0);
    }
}
