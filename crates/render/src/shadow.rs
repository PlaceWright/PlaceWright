//! Where the sun's shadow maps lie.
//!
//! The sun's shadows come from [`CASCADES`] depth pictures taken from the sun, each
//! covering a slice of what the camera sees: a small sharp one near the eye and wider,
//! coarser ones beyond. Nothing here touches the device.

use crate::math::{self, Mat4};
use crate::Camera;

/// How many shadow maps the sun has.
pub const CASCADES: usize = 3;

/// How far from the eye each map reaches, in studs. Past the last there are no shadows.
pub const REACH: [f32; CASCADES] = [28.0, 120.0, 520.0];

/// How far towards the sun, beyond what the camera sees, a block still casts a shadow.
pub const BEHIND: f32 = 2048.0;

/// One shadow map: the slice of the view it covers and how the world maps into it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cascade {
    /// World space to the map: x and y from -1 to 1 with y up, depth 0 nearest the sun
    /// and 1 farthest.
    pub matrix: Mat4,
    /// The distance from the eye, along its look, where this map ends.
    pub far: f32,
    /// How many studs one texel of the map covers.
    pub texel: f32,
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let length = dot(v, v).sqrt();
    [v[0] / length, v[1] / length, v[2] / length]
}

/// The sphere round the part of the view between two distances: how far along the look
/// its centre is, and its radius. A sphere, so that turning the camera does not change
/// the map's size.
fn slice_sphere(field_of_view: f32, aspect: f32, near: f32, far: f32) -> (f32, f32) {
    let tan = math::half_height(field_of_view);
    // The square of how far a corner is from the look, for each stud ahead.
    let k = tan * tan * (1.0 + aspect * aspect);
    if k >= (far - near) / (far + near) {
        (far, far * k.sqrt())
    } else {
        let centre = 0.5 * (far + near) * (1.0 + k);
        let radius = 0.5
            * ((far - near).powi(2)
                + 2.0 * (far * far + near * near) * k
                + (far + near).powi(2) * k * k)
                .sqrt();
        (centre, radius)
    }
}

/// The shadow maps for a camera and a light. `towards_light` need not be unit length;
/// `resolution` is the maps' side in texels.
///
/// Each map is square about the sphere round its slice, and moves in whole texels, so
/// a shadow's edge does not crawl as the camera moves.
pub fn cascades(
    camera: &Camera,
    aspect: f32,
    towards_light: [f32; 3],
    resolution: u32,
) -> [Cascade; CASCADES] {
    let aspect = if aspect.is_finite() && aspect > 0.0 {
        aspect
    } else {
        1.0
    };
    // The light's own axes: it looks along its -Z, as a camera does.
    let back = unit(towards_light);
    let hint = if back[1].abs() > 0.99 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let right = unit(cross(hint, back));
    let up = cross(back, right);

    let eye = camera.transform.position;
    let look = camera.transform.look();
    let mut near = math::NEAR;
    REACH.map(|far| {
        let (ahead, radius) = slice_sphere(camera.field_of_view, aspect, near, far);
        near = far;
        let centre = [
            eye[0] + look[0] * ahead,
            eye[1] + look[1] * ahead,
            eye[2] + look[2] * ahead,
        ];
        let texel = 2.0 * radius / resolution as f32;
        let snap = |along: f32| (along / texel).round() * texel;
        let (x, y, z) = (
            snap(dot(centre, right)),
            snap(dot(centre, up)),
            dot(centre, back),
        );
        let (nearest, farthest) = (z + radius + BEHIND, z - radius);
        let deep = 1.0 / (nearest - farthest);
        Cascade {
            matrix: [
                [right[0] / radius, up[0] / radius, -back[0] * deep, 0.0],
                [right[1] / radius, up[1] / radius, -back[1] * deep, 0.0],
                [right[2] / radius, up[2] / radius, -back[2] * deep, 0.0],
                [-x / radius, -y / radius, nearest * deep, 1.0],
            ],
            far,
            texel,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::transform_point;
    use crate::Transform;

    const SUN: [f32; 3] = [-0.558, 0.728, -0.399];

    fn camera() -> Camera {
        Camera {
            // Turned a quarter about Y, off the origin.
            transform: Transform {
                position: [13.0, 9.0, -40.0],
                rotation: [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
            },
            field_of_view: 70.0,
        }
    }

    /// The corners of the view at a distance along the look.
    fn corners(camera: &Camera, aspect: f32, distance: f32) -> Vec<[f32; 3]> {
        let tan = (camera.field_of_view.to_radians() / 2.0).tan();
        let mut out = Vec::new();
        for x in [-1.0, 1.0] {
            for y in [-1.0, 1.0] {
                out.push(camera.transform.point_to_world([
                    x * tan * aspect * distance,
                    y * tan * distance,
                    -distance,
                ]));
            }
        }
        out
    }

    #[test]
    fn each_map_holds_its_slice_of_the_view() {
        let (camera, aspect) = (camera(), 16.0 / 9.0);
        let maps = cascades(&camera, aspect, SUN, 2048);
        let mut near = math::NEAR;
        for map in maps {
            for distance in [near, map.far] {
                for corner in corners(&camera, aspect, distance) {
                    let at = transform_point(&map.matrix, corner);
                    // A texel of slack: the map moves in whole texels.
                    assert!(at[0].abs() <= 1.002 && at[1].abs() <= 1.002, "{at:?}");
                    assert!(at[2] > 0.0 && at[2] < 1.0, "{at:?}");
                    assert_eq!(at[3], 1.0);
                }
            }
            near = map.far;
        }
        assert_eq!(maps.map(|map| map.far), REACH);
    }

    #[test]
    fn nearer_the_sun_is_less_deep_and_a_far_caster_is_kept() {
        let camera = camera();
        let map = cascades(&camera, 1.5, SUN, 2048)[0];
        let ahead = camera.transform.point_to_world([0.0, 0.0, -10.0]);
        let towards = |studs: f32| {
            let sun = unit(SUN);
            [
                ahead[0] + sun[0] * studs,
                ahead[1] + sun[1] * studs,
                ahead[2] + sun[2] * studs,
            ]
        };
        let here = transform_point(&map.matrix, ahead);
        let above = transform_point(&map.matrix, towards(1500.0));
        // Straight towards the sun: the same place in the map, nearer.
        assert!((here[0] - above[0]).abs() < 1e-3 && (here[1] - above[1]).abs() < 1e-3);
        assert!(above[2] < here[2] && above[2] > 0.0);
    }

    #[test]
    fn a_map_moves_in_whole_texels() {
        let mut camera = camera();
        let resolution = 2048;
        for step in 0..5 {
            camera.transform.position[0] += 0.37 * step as f32;
            camera.transform.position[2] -= 0.11 * step as f32;
            for map in cascades(&camera, 1.5, SUN, resolution) {
                // Where the world's origin falls, in texels from the map's middle.
                let origin = transform_point(&map.matrix, [0.0; 3]);
                for along in [origin[0], origin[1]] {
                    let texels = along * resolution as f32 / 2.0;
                    assert!((texels - texels.round()).abs() < 0.02, "{texels}");
                }
            }
        }
    }

    #[test]
    fn a_texel_is_small_near_the_eye() {
        let maps = cascades(&camera(), 16.0 / 9.0, SUN, 2048);
        assert!(maps[0].texel < 0.06);
        assert!(maps[0].texel < maps[1].texel && maps[1].texel < maps[2].texel);
    }

    #[test]
    fn a_sun_straight_overhead_still_gives_maps() {
        for map in cascades(&camera(), 1.0, [0.0, 1.0, 0.0], 1024) {
            assert!(map.matrix.iter().flatten().all(|value| value.is_finite()));
        }
    }
}
