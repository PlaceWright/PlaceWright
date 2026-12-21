//! What a script asks of streaming, kept with a `Player` until the server takes it.

use std::cell::RefCell;

/// The points a `Player` asked to have streamed round, with `RequestStreamAroundAsync`,
/// and for how many seconds each. Kept with the `Player` by
/// [`DataModel::attached`](crate::DataModel::attached); the server takes them each turn.
#[derive(Debug, Default)]
pub struct StreamRequests(RefCell<Vec<([f32; 3], f64)>>);

impl StreamRequests {
    /// Asks for a point, for a number of seconds.
    pub fn ask(&self, position: [f32; 3], seconds: f64) {
        self.0.borrow_mut().push((position, seconds));
    }

    /// The points asked for since they were last taken.
    pub fn take(&self) -> Vec<([f32; 3], f64)> {
        std::mem::take(&mut self.0.borrow_mut())
    }
}
