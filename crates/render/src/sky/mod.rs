//! Where each of the six sky images lies round the eye.
//!
//! The sky is a cube seen from its middle. Each side image is upright, its top towards
//! +Y, and none is mirrored. Tilting the head back from the front image brings the up
//! image into view the same way up: its bottom edge meets the front image's top edge.
//! Tilting forward brings the down image, its top edge meeting the front's bottom.
//!
//! The sky shader does the same arithmetic; this copy is for whoever draws the images.

use crate::math::{dot, length};

/// One of the six sky images, named for the direction it is seen in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkyFace {
    /// +X.
    Right,
    /// +Y.
    Up,
    /// +Z.
    Back,
    /// -X.
    Left,
    /// -Y.
    Down,
    /// -Z.
    Front,
}

impl SkyFace {
    /// Every face, in the order the renderer holds them.
    pub const ALL: [SkyFace; 6] = [
        SkyFace::Right,
        SkyFace::Up,
        SkyFace::Back,
        SkyFace::Left,
        SkyFace::Down,
        SkyFace::Front,
    ];

    /// The direction the middle of the image is seen in.
    pub fn normal(self) -> [f32; 3] {
        match self {
            SkyFace::Right => [1.0, 0.0, 0.0],
            SkyFace::Up => [0.0, 1.0, 0.0],
            SkyFace::Back => [0.0, 0.0, 1.0],
            SkyFace::Left => [-1.0, 0.0, 0.0],
            SkyFace::Down => [0.0, -1.0, 0.0],
            SkyFace::Front => [0.0, 0.0, -1.0],
        }
    }

    /// The direction the image runs in from its left edge to its right.
    pub fn u_axis(self) -> [f32; 3] {
        match self {
            SkyFace::Right => [0.0, 0.0, 1.0],
            SkyFace::Left => [0.0, 0.0, -1.0],
            SkyFace::Back => [-1.0, 0.0, 0.0],
            SkyFace::Up | SkyFace::Down | SkyFace::Front => [1.0, 0.0, 0.0],
        }
    }

    /// The direction the image runs in from its top edge to its bottom.
    pub fn v_axis(self) -> [f32; 3] {
        match self {
            SkyFace::Up => [0.0, 0.0, -1.0],
            SkyFace::Down => [0.0, 0.0, 1.0],
            _ => [0.0, -1.0, 0.0],
        }
    }

    /// The direction a point of the image is seen in. `u` runs from 0 at the left edge
    /// to 1 at the right, `v` from 0 at the top to 1 at the bottom. Not unit length.
    pub fn direction(self, u: f32, v: f32) -> [f32; 3] {
        let (n, r, d) = (self.normal(), self.u_axis(), self.v_axis());
        let (across, down) = (2.0 * u - 1.0, 2.0 * v - 1.0);
        [
            n[0] + across * r[0] + down * d[0],
            n[1] + across * r[1] + down * d[1],
            n[2] + across * r[2] + down * d[2],
        ]
    }
}

/// The image a direction is seen in, and where in it, as [`SkyFace::direction`] counts.
pub fn face_point(direction: [f32; 3]) -> (SkyFace, [f32; 2]) {
    let mut face = SkyFace::Up;
    let mut most = f32::NEG_INFINITY;
    for candidate in SkyFace::ALL {
        let along = dot(direction, candidate.normal());
        if along > most {
            (face, most) = (candidate, along);
        }
    }
    let at = |axis: [f32; 3]| 0.5 + 0.5 * dot(direction, axis) / most;
    (face, [at(face.u_axis()), at(face.v_axis())])
}

/// A sky image made small: a few pixels each way, colours linear.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Small {
    pub width: u32,
    pub height: u32,
    /// Rows from the top.
    pub pixels: Vec<[f32; 3]>,
}

/// The sky's light on a face turned square to each of the six directions, in the
/// order of [`SkyFace::ALL`]: the sky's colour from every direction the face can see,
/// each weighed by how squarely it falls on the face. A sky of one colour gives that
/// colour. A side with no image counts as `missing`.
pub(crate) fn sky_light(
    faces: &[Option<&Small>; 6],
    missing: [f32; 3],
    turn: &[[f32; 3]; 3],
) -> [[f32; 3]; 6] {
    let one = Small {
        width: 1,
        height: 1,
        pixels: vec![missing],
    };
    let mut light = [[0.0f32; 3]; 6];
    for (face, small) in SkyFace::ALL.into_iter().zip(faces) {
        let small = small.unwrap_or(&one);
        // A lone pixel is counted as several, so its light is spread as a face's is.
        let (across, down) = (small.width.max(8), small.height.max(8));
        for y in 0..down {
            for x in 0..across {
                let (u, v) = (
                    (x as f32 + 0.5) / across as f32,
                    (y as f32 + 0.5) / down as f32,
                );
                let direction = face.direction(u, v);
                let length = length(direction);
                // How much of the sky the pixel covers, seen from the middle.
                let covers = 4.0 / (across * down) as f32 / (length * length * length);
                let pixel = small.pixels
                    [((y * small.height / down) * small.width + x * small.width / across) as usize];
                // Turned back from the images to the world.
                let world = [0, 1, 2].map(|axis| {
                    (0..3)
                        .map(|row| direction[row] * turn[row][axis])
                        .sum::<f32>()
                });
                for (towards, sum) in SkyFace::ALL.into_iter().zip(&mut light) {
                    let square = (dot(world, towards.normal()) / length).max(0.0);
                    let weight = covers * square / std::f32::consts::PI;
                    for channel in 0..3 {
                        sum[channel] += pixel[channel] * weight;
                    }
                }
            }
        }
    }
    light
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::cross;

    const STILL: [[f32; 3]; 3] = crate::Transform::IDENTITY.rotation;

    fn plain(color: [f32; 3]) -> Small {
        Small {
            width: 8,
            height: 8,
            pixels: vec![color; 64],
        }
    }

    #[test]
    fn a_sky_of_one_colour_lights_every_face_alike() {
        let sky = plain([0.2, 0.4, 0.8]);
        for light in sky_light(&[Some(&sky); 6], [0.0; 3], &STILL) {
            for (channel, expected) in light.iter().zip([0.2, 0.4, 0.8]) {
                assert!((channel - expected).abs() < 0.01 * expected, "{light:?}");
            }
        }
        // A sky with no images is the colour that stands in for them.
        for light in sky_light(&[None; 6], [0.5; 3], &STILL) {
            assert!((light[0] - 0.5).abs() < 0.01, "{light:?}");
        }
    }

    #[test]
    fn a_face_is_lit_most_by_the_sky_it_is_turned_to() {
        let (bright, dark) = (plain([1.0; 3]), plain([0.0; 3]));
        // Only the sky overhead is bright.
        let faces = [
            Some(&dark),
            Some(&bright),
            Some(&dark),
            Some(&dark),
            Some(&dark),
            Some(&dark),
        ];
        let light = sky_light(&faces, [0.0; 3], &STILL);
        let (up, side, down) = (light[1][0], light[0][0], light[4][0]);
        assert!(up > 0.5 && up < 1.0);
        assert!(side > 0.02 && side < 0.25 * up);
        assert_eq!(down, 0.0);
        assert_eq!(light[0], light[2]);
        assert_eq!(light[0], light[3]);
        // Turned a quarter about Z, what was overhead lights one side.
        let turn = [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let turned = sky_light(&faces, [0.0; 3], &turn);
        assert!((turned[3][0] - up).abs() < 1e-5, "{turned:?}");
    }

    #[test]
    fn no_image_is_mirrored_seen_from_inside() {
        // From inside, right crossed with up points back at the eye.
        for face in SkyFace::ALL {
            let (n, d) = (face.normal(), face.v_axis());
            let up = [-d[0], -d[1], -d[2]];
            assert_eq!(cross(face.u_axis(), up), [-n[0], -n[1], -n[2]], "{face:?}");
        }
    }

    #[test]
    fn a_direction_finds_the_point_it_came_from() {
        for face in SkyFace::ALL {
            for (u, v) in [(0.5, 0.5), (0.1, 0.8), (0.95, 0.05)] {
                let (found, at) = face_point(face.direction(u, v));
                assert_eq!(found, face);
                assert!((at[0] - u).abs() < 1e-5 && (at[1] - v).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn the_images_meet_edge_to_edge() {
        // The top of the front image is the bottom of the up image, the same way round.
        for u in [0.0, 0.3, 1.0] {
            assert_eq!(
                SkyFace::Front.direction(u, 0.0),
                SkyFace::Up.direction(u, 1.0)
            );
            assert_eq!(
                SkyFace::Front.direction(u, 1.0),
                SkyFace::Down.direction(u, 0.0)
            );
        }
        // Going right from the front image comes to the right image.
        for v in [0.0, 0.6, 1.0] {
            assert_eq!(
                SkyFace::Front.direction(1.0, v),
                SkyFace::Right.direction(0.0, v)
            );
            assert_eq!(
                SkyFace::Right.direction(1.0, v),
                SkyFace::Back.direction(0.0, v)
            );
            assert_eq!(
                SkyFace::Back.direction(1.0, v),
                SkyFace::Left.direction(0.0, v)
            );
            assert_eq!(
                SkyFace::Left.direction(1.0, v),
                SkyFace::Front.direction(0.0, v)
            );
        }
    }
}
