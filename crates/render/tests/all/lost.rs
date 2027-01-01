//! A graphics device lost on purpose.

use placewright_render::Renderer;

use crate::live::frame;
use crate::support::renderer;

/// It is told at once, though the device is still at what it was last given to draw: a slow
/// one is for seconds, and a picture asked of it meanwhile would fail.
#[test]
fn a_device_lost_while_it_draws_is_told_of_at_once() {
    let Some(mut renderer) = renderer(2048, 2048, true) else {
        return;
    };
    let frame = frame();
    for _ in 0..4 {
        renderer.render(&frame);
    }
    assert_eq!(renderer.stopped(), None);
    renderer.lose(false);
    assert!(renderer.stopped().is_some());
}
