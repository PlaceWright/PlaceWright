//! What the handles in the view go by: where a way of looking meets a line or a plane,
//! steps, and turns. What the handles do is in the tools.

use placewright_core::value::vector::{add, cross, direction, dot, scale, sub};
use placewright_core::value::CFrame;

use crate::pick::Ray;

/// The nearest whole number of steps. No step leaves it as it is.
pub fn snap(far: f32, step: f32) -> f32 {
    match step > 0.0 {
        true => (far / step).round() * step,
        false => far,
    }
}

/// How far along a line from `origin` in a `way` of length 1 the ray comes nearest to it.
/// `None` where the two go the same way.
pub fn along_line(ray: Ray, origin: [f32; 3], way: [f32; 3]) -> Option<f32> {
    let looks = direction(ray.1)?;
    let between = sub(ray.0, origin);
    let same = dot(looks, way);
    let apart = 1.0 - same * same;
    if apart < 1e-4 {
        return None;
    }
    Some((dot(between, way) - same * dot(between, looks)) / apart)
}

/// Where a ray meets a plane that faces a way. `None` where it runs beside it or away.
pub fn on_plane(ray: Ray, point: [f32; 3], faces: [f32; 3]) -> Option<[f32; 3]> {
    let against = dot(ray.1, faces);
    if against.abs() < 1e-6 {
        return None;
    }
    let away = dot(sub(point, ray.0), faces) / against;
    (away > 0.0).then(|| add(ray.0, scale(ray.1, away)))
}

/// Two ways along a plane that faces a way, each as near to an axis of the world as it can be.
pub fn across(faces: [f32; 3]) -> [[f32; 3]; 2] {
    let least = (0..3).min_by(|a, b| faces[*a].abs().total_cmp(&faces[*b].abs()));
    let mut axis = [0.0; 3];
    axis[least.unwrap_or(0)] = 1.0;
    let first = sub(axis, scale(faces, dot(axis, faces)));
    let first = direction(first).unwrap_or(axis);
    [first, cross(faces, first)]
}

/// A turn of so many degrees about an axis through the origin. A quarter of a turn and its
/// like are exact, so that what was level stays level.
pub fn turn(axis: [f32; 3], degrees: f32) -> CFrame {
    let whole = CFrame::from_axis_angle(axis, f64::from(degrees).to_radians());
    if degrees % 90.0 != 0.0 {
        return whole;
    }
    let near = |n: f32| match (n - n.round()).abs() < 1e-6 {
        true => n.round() + 0.0,
        false => n,
    };
    CFrame {
        rotation: whole.rotation.map(|row| row.map(near)),
        ..whole
    }
}

/// Where something is once all is turned about a point.
pub fn turned_about(at: CFrame, point: [f32; 3], by: &CFrame) -> CFrame {
    let position = add(point, by.vector_to_world(sub(at.position, point)));
    CFrame {
        position,
        ..by.times(&at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_followed_and_steps_are_whole() {
        let ray = ([3.3, 5.0, 10.0], [0.0, 0.0, -2.0]);
        let far = along_line(ray, [0.0; 3], [1.0, 0.0, 0.0]).unwrap();
        assert!((far - 3.3).abs() < 1e-5);
        assert_eq!(snap(far, 1.0), 3.0);
        assert_eq!(snap(far, 0.0), far);
        assert_eq!(snap(-3.3, 0.5), -3.5);
        assert!(along_line(ray, [0.0; 3], [0.0, 0.0, 1.0]).is_none());
        let met = on_plane(ray, [0.0; 3], [0.0, 0.0, 1.0]).unwrap();
        assert_eq!(met, [3.3, 5.0, 0.0]);
        assert!(on_plane(ray, [0.0; 3], [0.0, 1.0, 0.0]).is_none());
    }

    #[test]
    fn a_quarter_of_a_turn_is_exact() {
        let by = turn([0.0, 1.0, 0.0], 90.0);
        let at = CFrame {
            position: [2.0, 1.0, 0.0],
            ..CFrame::IDENTITY
        };
        let there = turned_about(at, [1.0, 0.0, 0.0], &by);
        assert_eq!(there.position, [1.0, 1.0, -1.0]);
        let back = (0..3).fold(there, |at, _| turned_about(at, [1.0, 0.0, 0.0], &by));
        assert_eq!(back, at);
    }

    #[test]
    fn a_plane_has_two_ways_along_it() {
        for faces in [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.6, 0.8, 0.0]] {
            let [a, b] = across(faces);
            for (one, other) in [(a, b), (a, faces), (b, faces)] {
                assert!(dot(one, other).abs() < 1e-6, "{faces:?}");
            }
        }
    }
}
