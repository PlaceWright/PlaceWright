//! What the tests that draw and read back pixels share.

use placewright_render::{Gpu, Graphics, Image, Instance, WgpuRenderer};

/// A renderer of pictures this large, into a target that encodes sRGB itself or not.
/// `None`, with a note, where there is no graphics adapter, unless
/// `PLACEWRIGHT_REQUIRE_GRAPHICS` says there must be one. With
/// `PLACEWRIGHT_SOFTWARE_GRAPHICS` it draws in software, as a machine with no graphics
/// card does.
pub fn renderer(width: u32, height: u32, encodes: bool) -> Option<WgpuRenderer> {
    let gpu = match std::env::var_os("PLACEWRIGHT_SOFTWARE_GRAPHICS") {
        Some(_) => Gpu::Software,
        None => Gpu::Best,
    };
    match pollster::block_on(Graphics::request_timed(&Instance::new(), gpu)) {
        Ok(graphics) => Some(WgpuRenderer::attached(
            graphics.off_screen(width, height, encodes),
        )),
        Err(error) => {
            assert!(
                std::env::var_os("PLACEWRIGHT_REQUIRE_GRAPHICS").is_none(),
                "{error}"
            );
            println!("SKIPPED: no graphics adapter");
            None
        }
    }
}

pub fn rgb(image: &Image, x: u32, y: u32) -> [u8; 3] {
    let [r, g, b, _] = image.pixel(x, y);
    [r, g, b]
}

/// Whether two colours are within `by` of each other in every channel.
pub fn near(got: [u8; 3], wanted: [u8; 3], by: u8) -> bool {
    got.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= by)
}

#[track_caller]
pub fn close(got: [u8; 3], wanted: [u8; 3], by: u8) {
    assert!(near(got, wanted, by), "got {got:?}, wanted {wanted:?}");
}
