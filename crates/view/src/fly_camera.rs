//! A camera flown by hand, for looking round a place: the player's during development, and
//! the editor's.
//!
//! This is not the game's camera: no script sees it or moves it. In the player it goes when
//! the camera scripts drive the picture.

use placewright_render::{Camera, Transform};

/// Studs flown in a second, until told otherwise.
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
    Slow,
    /// While held, moving the mouse turns the camera.
    Look,
}

#[derive(Clone, Debug)]
pub struct FlyCamera {
    position: [f32; 3],
    /// The turn about the world's Y, in radians. 0 looks along -Z; more turns left.
    yaw: f32,
    /// The tilt, in radians. More looks up.
    pitch: f32,
    field_of_view: f32,
    speed: f32,
    held: [bool; 9],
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

    /// A camera where another is, looking where it looks. It stands upright whatever that one
    /// does.
    pub fn from_camera(camera: &Camera) -> Self {
        let at = &camera.transform;
        Self::along(at.position, at.look(), camera.field_of_view)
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
            speed: SPEED,
            held: [false; 9],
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
            ..Camera::default()
        }
    }

    /// A control was pressed or let go.
    pub fn hold(&mut self, control: Control, held: bool) {
        self.held[control as usize] = held;
    }

    /// Lets go of everything, as when the window loses the keyboard.
    pub fn release_all(&mut self) {
        self.held = [false; 9];
    }

    /// Flies this many studs in a second from now on.
    pub fn set_speed(&mut self, speed: f32) {
        self.speed = speed;
    }

    /// Whether it is being flown, so that the picture changes from frame to frame.
    pub fn is_flying(&self) -> bool {
        use Control::{Back, Down, Forward, Left, Right, Up};
        [Forward, Back, Left, Right, Up, Down]
            .into_iter()
            .any(|control| self.holding(control))
    }

    /// Moves it at once, so many studs to its right, up and ahead, as it sees them.
    pub fn slide(&mut self, [right, up, ahead]: [f32; 3]) {
        let to = self.camera().transform;
        self.position = to.point_to_world([right, up, -ahead]);
    }

    /// Backs off the way it looks until a ball is in the middle of the picture, whole.
    pub fn show_ball(&mut self, middle: [f32; 3], radius: f32) {
        let half = (self.field_of_view.to_radians() / 2.0).sin().max(0.01);
        self.position = middle;
        self.slide([0.0, 0.0, -radius / half]);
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
        let fast = match (self.holding(Control::Fast), self.holding(Control::Slow)) {
            (true, _) => FAST,
            (_, true) => 1.0 / FAST,
            _ => 1.0,
        };
        // Two controls at once fly no faster than one.
        let scale = self.speed * fast * seconds / length.max(1.0);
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
    fn it_takes_up_where_another_looks_and_backs_off_to_show_a_ball() {
        let first = FlyCamera::looking_at([5.0, 9.0, 2.0], [0.0; 3]).camera();
        let mut fly = FlyCamera::from_camera(&first);
        let camera = fly.camera();
        assert!(close(camera.transform.look(), first.transform.look()));
        assert_eq!(camera.transform.position, first.transform.position);

        fly.show_ball([10.0, 0.0, 0.0], 2.0);
        let camera = fly.camera().transform;
        assert!(close(camera.look(), first.transform.look()));
        let away = camera.position;
        let far = ((away[0] - 10.0).powi(2) + away[1].powi(2) + away[2].powi(2)).sqrt();
        let half = (Camera::default().field_of_view.to_radians() / 2.0).sin();
        assert!((far - 2.0 / half).abs() < 1e-3);
        // What it looks at is still ahead of it.
        assert!(close(
            camera.point_to_world([0.0, 0.0, -far]),
            [10.0, 0.0, 0.0]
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
