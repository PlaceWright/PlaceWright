//! From the brightness and the two colour differences a codec keeps to red, green and
//! blue: ITU-R BT.601 in its narrow range, the only one VP8 has.

/// How far each product is shifted down again.
const SHIFT: i32 = 14;

fn fixed(factor: f64) -> i32 {
    (factor * f64::from(1 << SHIFT)).round() as i32
}

/// The planes of a picture: brightness for each pixel, colour for each four.
pub(crate) struct Planes<'a> {
    pub size: [usize; 2],
    pub y: &'a [u8],
    pub u: &'a [u8],
    pub v: &'a [u8],
    pub y_stride: usize,
    pub uv_stride: usize,
}

/// The picture as rows of red, green, blue and an alpha of 255.
pub(crate) fn to_rgba(planes: &Planes<'_>) -> Vec<u8> {
    let [width, height] = planes.size;
    let bright = fixed(255.0 / 219.0);
    let [red, green_u, green_v, blue] = [
        fixed(255.0 / 224.0 * 1.402),
        fixed(255.0 / 224.0 * 1.772 * 0.114 / 0.587),
        fixed(255.0 / 224.0 * 1.402 * 0.299 / 0.587),
        fixed(255.0 / 224.0 * 1.772),
    ];
    let mut rgba = vec![255; width * height * 4];
    for (row, out) in rgba.chunks_exact_mut((width * 4).max(1)).enumerate() {
        let y = &planes.y[row * planes.y_stride..][..width];
        let half = row / 2 * planes.uv_stride;
        let wide = width.div_ceil(2);
        let (u, v) = (&planes.u[half..][..wide], &planes.v[half..][..wide]);
        let pairs = out.chunks_mut(8).zip(y.chunks(2)).zip(u.iter().zip(v));
        for ((out, y), (u, v)) in pairs {
            let (u, v) = (i32::from(*u) - 128, i32::from(*v) - 128);
            let round = 1 << (SHIFT - 1);
            let more = [
                red * v + round,
                round - green_u * u - green_v * v,
                blue * u + round,
            ];
            for (pixel, y) in out.chunks_exact_mut(4).zip(y) {
                let y = (i32::from(*y) - 16) * bright;
                for (channel, more) in pixel.iter_mut().zip(more) {
                    *channel = ((y + more) >> SHIFT).clamp(0, 255) as u8;
                }
            }
        }
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_colours_come_out() {
        for (yuv, rgb) in [
            ([16, 128, 128], [0, 0, 0]),
            ([235, 128, 128], [255, 255, 255]),
            ([81, 90, 240], [255, 0, 0]),
            ([145, 54, 34], [0, 255, 0]),
            ([41, 240, 110], [0, 0, 255]),
        ] {
            // Three pixels by three, so the last row and column have half a colour.
            let picture = to_rgba(&Planes {
                size: [3, 3],
                y: &[yuv[0]; 12],
                u: &[yuv[1]; 4],
                v: &[yuv[2]; 4],
                y_stride: 4,
                uv_stride: 2,
            });
            assert_eq!(picture.len(), 36);
            for pixel in picture.chunks(4) {
                for (found, wanted) in pixel.iter().zip(rgb) {
                    assert!(found.abs_diff(wanted) <= 2, "{yuv:?}: {pixel:?}");
                }
                assert_eq!(pixel[3], 255);
            }
        }
    }
}
