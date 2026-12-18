//! A camera flown by hand, for looking round a place during development.
//!
//! This is not the game's camera: no script sees it or moves it. It goes when the
//! camera scripts drive the picture.

use placewright_render::{Camera, Transform};

/// Studs flown in a second.
const SPEED: f32 = 32.0;
/// How many times faster with the fast control held.
const FAST: f32 = 5.0;
/// Radians turned for each unit the mouse moves.
const TURN: f32 = 0.004;
/// The steepest the camera looks up or down, in radians: just short of straight.
const STEEPEST: f32 = 1.55;

/// Something held down to fly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Forward,
    Back,
    Left,
    Right,
    Up,
    Down,
    Fast,
    /// While held, moving the mouse turns the camera.
    Look,
}

#[derive(Debug)]
pub struct FlyCamera {
    position: [f32; 3],
    /// The turn about the world's Y, in radians. 0 looks along -Z; more turns left.
    yaw: f32,
    /// The tilt, in radians. More looks up.
    pitch: f32,
    field_of_view: f32,
    held: [bool; 8],
}

impl FlyCamera {
    /// A camera at `position` looking at `target`.
    pub fn looking_at(position: [f32; 3], target: [f32; 3]) -> Self {
        let look = [
            target[0] - position[0],
            target[1] - position[1],
            target[2] - position[2],
        ];
        Self::along(position, look, Camera::default().field_of_view)
    }

    /// A camera where `camera` is, looking the way it looks. Any roll is dropped: this
    /// camera stays level. `None` if the camera's numbers are not usable.
    pub fn from_camera(camera: &Camera) -> Option<Self> {
        let numbers = camera
            .transform
            .position
            .iter()
            .chain(camera.transform.rotation.iter().flatten());
        let usable = numbers
            .chain([&camera.field_of_view])
            .all(|n| n.is_finite());
        usable.then(|| {
            Self::along(
                camera.transform.position,
                camera.transform.look(),
                camera.field_of_view,
            )
        })
    }

    fn along(position: [f32; 3], look: [f32; 3], field_of_view: f32) -> Self {
        let flat = (look[0] * look[0] + look[2] * look[2]).sqrt();
        // Straight up or down has no heading; keep the default one.
        let yaw = if flat > 1e-6 {
            (-look[0]).atan2(-look[2])
        } else {
            0.0
        };
        FlyCamera {
            position,
            yaw,
            pitch: look[1].atan2(flat).clamp(-STEEPEST, STEEPEST),
            field_of_view,
            held: [false; 8],
        }
    }

    /// The camera to draw through.
    pub fn camera(&self) -> Camera {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        let right = [cos_yaw, 0.0, -sin_yaw];
        let up = [sin_pitch * sin_yaw, cos_pitch, sin_pitch * cos_yaw];
        let back = [sin_yaw * cos_pitch, -sin_pitch, cos_yaw * cos_pitch];
        Camera {
            transform: Transform {
                position: self.position,
                rotation: [
                    [right[0], up[0], back[0]],
                    [right[1], up[1], back[1]],
                    [right[2], up[2], back[2]],
                ],
            },
            field_of_view: self.field_of_view,
        }
    }

    /// A control was pressed or let go.
    pub fn hold(&mut self, control: Control, held: bool) {
        self.held[control as usize] = held;
    }

    /// Lets go of everything, as when the window loses the keyboard.
    pub fn release_all(&mut self) {
        self.held = [false; 8];
    }

    fn holding(&self, control: Control) -> bool {
        self.held[control as usize]
    }

    /// The mouse moved this far right and down. Turns the camera if `Look` is held.
    pub fn mouse_moved(&mut self, right: f32, down: f32) {
        if self.holding(Control::Look) {
            self.yaw -= right * TURN;
            self.pitch = (self.pitch - down * TURN).clamp(-STEEPEST, STEEPEST);
        }
    }

    /// Flies for `seconds` the way the held controls say: forward and back along the
    /// look, left and right across it, up and down along the world's Y.
    pub fn advance(&mut self, seconds: f32) {
        let push = |more: Control, less: Control| {
            f32::from(u8::from(self.holding(more))) - f32::from(u8::from(self.holding(less)))
        };
        let forward = push(Control::Forward, Control::Back);
        let right = push(Control::Right, Control::Left);
        let up = push(Control::Up, Control::Down);
        let transform = self.camera().transform;
        let (look, side) = (transform.look(), transform.axis(0));
        let mut step = [
            look[0] * forward + side[0] * right,
            look[1] * forward + side[1] * right + up,
            look[2] * forward + side[2] * right,
        ];
        let length = (step[0] * step[0] + step[1] * step[1] + step[2] * step[2]).sqrt();
        if length < 1e-6 {
            return;
        }
        let fast = if self.holding(Control::Fast) {
            FAST
        } else {
            1.0
        };
        // Two controls at once fly no faster than one.
        let scale = SPEED * fast * seconds / length.max(1.0);
        for (at, by) in self.position.iter_mut().zip(&mut step) {
            *at += *by * scale;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
    }

    #[test]
    fn it_looks_at_what_it_is_pointed_at() {
        let camera = FlyCamera::looking_at([0.0, 10.0, 10.0], [0.0, 0.0, 0.0]).camera();
        let s = 0.5f32.sqrt();
        assert!(close(camera.transform.look(), [0.0, -s, -s]));
        // Level: its right has no height, and its up points up.
        assert!(close(camera.transform.axis(0), [1.0, 0.0, 0.0]));
        assert!(camera.transform.axis(1)[1] > 0.0);
    }

    #[test]
    fn it_starts_where_a_camera_is_and_looks_the_same_way() {
        for target in [[5.0, 0.0, 3.0], [-4.0, 9.0, -1.0], [2.0, 2.0, 40.0]] {
            let first = FlyCamera::looking_at([1.0, 2.0, 3.0], target).camera();
            let second = FlyCamera::from_camera(&first).unwrap().camera();
            assert_eq!(second.transform.position, [1.0, 2.0, 3.0]);
            assert!(close(second.transform.look(), first.transform.look()));
        }
    }

    #[test]
    fn a_camera_with_unusable_numbers_is_refused() {
        let mut camera = Camera::default();
        camera.transform.position[1] = f32::NAN;
        assert!(FlyCamera::from_camera(&camera).is_none());
    }

    #[test]
    fn its_axes_are_square_and_right_handed() {
        let mut fly = FlyCamera::looking_at([0.0; 3], [3.0, -2.0, 1.0]);
        fly.hold(Control::Look, true);
        fly.mouse_moved(40.0, -25.0);
        let t = fly.camera().transform;
        let (x, y, z) = (t.axis(0), t.axis(1), t.axis(2));
        let cross = [
            x[1] * y[2] - x[2] * y[1],
            x[2] * y[0] - x[0] * y[2],
            x[0] * y[1] - x[1] * y[0],
        ];
        assert!(close(cross, z));
        let length = |v: [f32; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        assert!((length(x) - 1.0).abs() < 1e-4 && (length(y) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn the_mouse_turns_it_only_while_look_is_held() {
        let mut fly = FlyCamera::looking_at([0.0; 3], [0.0, 0.0, -1.0]);
        fly.mouse_moved(100.0, 0.0);
        assert!(close(fly.camera().transform.look(), [0.0, 0.0, -1.0]));

        fly.hold(Control::Look, true);
        fly.mouse_moved(100.0, 0.0);
        // Mouse right turns right: towards +X.
        assert!(fly.camera().transform.look()[0] > 0.1);
        fly.mouse_moved(0.0, 100.0);
        // Mouse down looks down.
        assert!(fly.camera().transform.look()[1] < -0.1);
    }

    #[test]
    fn it_cannot_tip_over() {
        let mut fly = FlyCamera::looking_at([0.0; 3], [0.0, 0.0, -1.0]);
        fly.hold(Control::Look, true);
        fly.mouse_moved(0.0, -100_000.0);
        let camera = fly.camera();
        assert!(camera.transform.look()[1] < 1.0);
        assert!(camera.transform.axis(1)[1] > 0.0);
    }

    #[test]
    fn it_flies_along_its_look_and_the_worlds_up() {
        let mut fly = FlyCamera::looking_at([0.0; 3], [0.0, 0.0, -1.0]);
        fly.advance(1.0);
        assert_eq!(fly.camera().transform.position, [0.0; 3]);

        fly.hold(Control::Forward, true);
        fly.advance(0.5);
        assert!(close(
            fly.camera().transform.position,
            [0.0, 0.0, -SPEED / 2.0]
        ));

        fly.hold(Control::Forward, false);
        fly.hold(Control::Right, true);
        fly.hold(Control::Fast, true);
        fly.advance(1.0);
        assert!(close(
            fly.camera().transform.position,
            [SPEED * FAST, 0.0, -SPEED / 2.0]
        ));

        fly.release_all();
        fly.hold(Control::Up, true);
        fly.advance(1.0);
        assert!(close(
            fly.camera().transform.position,
            [SPEED * FAST, SPEED, -SPEED / 2.0]
        ));
    }

    #[test]
    fn two_controls_at_once_fly_no_faster() {
        let mut fly = FlyCamera::looking_at([0.0; 3], [0.0, 0.0, -1.0]);
        fly.hold(Control::Forward, true);
        fly.hold(Control::Right, true);
        fly.advance(1.0);
        let p = fly.camera().transform.position;
        assert!(((p[0] * p[0] + p[2] * p[2]).sqrt() - SPEED).abs() < 1e-3);
    }
}
