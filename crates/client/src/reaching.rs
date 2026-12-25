//! What the client's player reaches for in the world: detectors, prompts and drags.

use std::rc::Rc;

use placewright_gui::{Camera, View};

use crate::Client;

impl Client {
    /// What the player sees through, in the interface's pixels.
    pub(crate) fn view(&self) -> View {
        let camera = self.runtime.camera();
        let model = self.runtime.model().borrow();
        let size = camera.and_then(|camera| model.read(camera.instance).pair("ViewportSize"));
        View {
            size: size.unwrap_or_default(),
            camera: camera.map(|camera| Camera {
                cframe: camera.cframe,
                field_of_view: camera.field_of_view,
                parallel: camera.parallel,
                takes_in: camera.takes_in,
            }),
        }
    }

    /// Follows what the player pointed at and pressed in the frame.
    pub(crate) fn reach(&mut self, passed: f64) {
        if self.player.is_none() {
            return;
        }
        let input = self.runtime.gui().surroundings.input;
        let view = self.view();
        self.interact
            .frame(self.runtime.model(), &view, input, passed);
        if let Some(input) = self.interact.preferred() {
            self.runtime.gui().surroundings.input = input;
        }
    }

    /// The image a detector under the pointer has it wear: empty for the usual hand, and
    /// `None` away from any.
    pub fn reaching_icon(&self) -> Option<Rc<str>> {
        self.interact.icon(&self.runtime.model().borrow())
    }
}
