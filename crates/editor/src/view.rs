//! The part of the window the world is in, and where things in the world are in it.

use egui::{Pos2, Rect, Response, Ui};
use placewright_core::value::CFrame;
use placewright_core::InstanceId;
use placewright_gui::View;
use placewright_render::Camera;

/// The nearest to the camera a line in the world is drawn from, in studs.
const NEAR: f32 = 0.05;

/// Where the world is in the window, and the camera it is seen from.
#[derive(Clone, Copy, Debug)]
pub struct Shown {
    /// In points.
    pub rect: Rect,
    pub camera: Camera,
}

/// What a tool is given of the view.
pub struct ViewInput<'a> {
    pub ui: &'a Ui,
    pub shown: Shown,
    /// The pointer over the world.
    pub response: &'a Response,
    /// The first part the pointer is over, if it is over one.
    pub over: Option<InstanceId>,
}

impl Shown {
    /// Where the camera is.
    fn eye(&self) -> CFrame {
        CFrame {
            position: self.camera.transform.position,
            rotation: self.camera.transform.rotation,
        }
    }

    fn through(&self) -> View {
        let Camera {
            field_of_view,
            parallel,
            takes_in,
            ..
        } = self.camera;
        View {
            size: [self.rect.width(), self.rect.height()],
            beyond: [0.0; 4],
            camera: Some(placewright_gui::Camera {
                cframe: self.eye(),
                field_of_view,
                parallel,
                takes_in,
            }),
        }
    }

    /// From where and which way a point of the window is looked through.
    pub fn ray(&self, at: Pos2) -> Option<([f32; 3], [f32; 3])> {
        let at = at - self.rect.min;
        self.through().ray([at.x, at.y])
    }

    /// How many studs so many points of the window are, at a place in the world. `None` for
    /// one behind the camera.
    pub fn studs(&self, at: [f32; 3], points: f32) -> Option<f32> {
        let right = self.eye().right_vector();
        let beside = [0, 1, 2].map(|axis| at[axis] + right[axis]);
        let [a, b] = [self.point(at)?, self.point(beside)?];
        Some(points / a.distance(b).max(1e-3))
    }

    /// Where a point in the world is in the window. `None` for one behind the camera.
    pub fn point(&self, at: [f32; 3]) -> Option<Pos2> {
        self.line([at; 2]).map(|[at, _]| at)
    }

    /// Where a line in the world is in the window, cut off where it goes behind the camera.
    pub fn line(&self, ends: [[f32; 3]; 2]) -> Option<[Pos2; 2]> {
        let through = self.through();
        let eye = self.eye();
        let ahead = ends.map(|end| -eye.point_to_object(end)[2]);
        if ahead[0] < NEAR && ahead[1] < NEAR {
            return None;
        }
        let mut cut = ends;
        for (end, other) in [(0, 1), (1, 0)] {
            if ahead[end] < NEAR {
                let share = (NEAR - ahead[end]) / (ahead[other] - ahead[end]);
                cut[end] =
                    [0, 1, 2].map(|i| ends[end][i] + (ends[other][i] - ends[end][i]) * share);
            }
        }
        let [a, b] = cut.map(|end| through.pixel(end));
        let at = |[x, y]: [f32; 2]| self.rect.min + egui::vec2(x, y);
        Some([at(a?), at(b?)])
    }
}
