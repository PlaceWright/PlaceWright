//! The pictures of a gamepad's buttons and a mouse's, drawn in code from strokes: what
//! `UserInputService:GetImageForKeyCode` names. The letters and shapes are our own
//! drawing.

use placewright_core::input::GLYPHS;
use placewright_render::Image;

const SIZE: u32 = 64;
const WHITE: [f32; 3] = [255.0; 3];
const DARK: [f32; 3] = [30.0, 33.0, 41.0];

/// A line from one point to another. A picture is 1 wide and 1 high, Y down.
type Stroke = [f32; 4];

/// The name each picture is asked for by, and the picture.
pub fn all() -> impl Iterator<Item = (String, Image)> {
    GLYPHS.iter().map(|name| {
        (
            format!("placewright://keys/{}", name.to_lowercase()),
            draw(name),
        )
    })
}

/// The strokes of a sign in a box 1 wide and 1 high.
fn sign(sign: char) -> &'static [Stroke] {
    match sign {
        'A' => &[
            [0.0, 1.0, 0.5, 0.0],
            [0.5, 0.0, 1.0, 1.0],
            [0.2, 0.65, 0.8, 0.65],
        ],
        'B' => &[
            [0.0, 0.0, 0.0, 1.0],
            [0.0, 0.0, 0.7, 0.0],
            [0.7, 0.0, 0.9, 0.24],
            [0.9, 0.24, 0.7, 0.48],
            [0.0, 0.48, 0.75, 0.48],
            [0.75, 0.48, 1.0, 0.74],
            [1.0, 0.74, 0.75, 1.0],
            [0.0, 1.0, 0.75, 1.0],
        ],
        'X' => &[[0.0, 0.0, 1.0, 1.0], [1.0, 0.0, 0.0, 1.0]],
        'Y' => &[
            [0.0, 0.0, 0.5, 0.5],
            [1.0, 0.0, 0.5, 0.5],
            [0.5, 0.5, 0.5, 1.0],
        ],
        'L' => &[[0.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.85, 1.0]],
        'R' => &[
            [0.0, 0.0, 0.0, 1.0],
            [0.0, 0.0, 0.75, 0.0],
            [0.75, 0.0, 1.0, 0.27],
            [1.0, 0.27, 0.75, 0.54],
            [0.0, 0.54, 0.75, 0.54],
            [0.5, 0.54, 1.0, 1.0],
        ],
        'S' => &[
            [0.95, 0.12, 0.7, 0.0],
            [0.7, 0.0, 0.25, 0.0],
            [0.25, 0.0, 0.0, 0.25],
            [0.0, 0.25, 0.25, 0.48],
            [0.25, 0.48, 0.75, 0.52],
            [0.75, 0.52, 1.0, 0.76],
            [1.0, 0.76, 0.75, 1.0],
            [0.75, 1.0, 0.25, 1.0],
            [0.25, 1.0, 0.02, 0.88],
        ],
        'T' => &[[0.0, 0.0, 1.0, 0.0], [0.5, 0.0, 0.5, 1.0]],
        '1' => &[[0.2, 0.2, 0.5, 0.0], [0.5, 0.0, 0.5, 1.0]],
        '2' => &[
            [0.0, 0.2, 0.25, 0.0],
            [0.25, 0.0, 0.75, 0.0],
            [0.75, 0.0, 1.0, 0.27],
            [1.0, 0.27, 0.0, 1.0],
            [0.0, 1.0, 1.0, 1.0],
        ],
        '3' => &[
            [0.0, 0.0, 1.0, 0.0],
            [1.0, 0.0, 0.5, 0.42],
            [0.5, 0.42, 1.0, 0.7],
            [1.0, 0.7, 0.7, 1.0],
            [0.7, 1.0, 0.0, 0.92],
        ],
        // Three bars, two sheets, a square, a triangle, and a tray something leaves.
        '=' => &[
            [0.0, 0.1, 1.0, 0.1],
            [0.0, 0.5, 1.0, 0.5],
            [0.0, 0.9, 1.0, 0.9],
        ],
        'v' => &[
            [0.0, 0.0, 0.65, 0.0],
            [0.65, 0.0, 0.65, 0.65],
            [0.65, 0.65, 0.0, 0.65],
            [0.0, 0.65, 0.0, 0.0],
            [0.35, 1.0, 1.0, 1.0],
            [1.0, 1.0, 1.0, 0.35],
        ],
        'q' => &[
            [0.0, 0.0, 1.0, 0.0],
            [1.0, 0.0, 1.0, 1.0],
            [1.0, 1.0, 0.0, 1.0],
            [0.0, 1.0, 0.0, 0.0],
        ],
        't' => &[
            [0.5, 0.0, 1.0, 0.9],
            [1.0, 0.9, 0.0, 0.9],
            [0.0, 0.9, 0.5, 0.0],
        ],
        's' => &[
            [0.5, 0.65, 0.5, 0.0],
            [0.25, 0.25, 0.5, 0.0],
            [0.75, 0.25, 0.5, 0.0],
            [0.0, 0.55, 0.0, 1.0],
            [0.0, 1.0, 1.0, 1.0],
            [1.0, 1.0, 1.0, 0.55],
        ],
        _ => &[],
    }
}

/// The signs on a button.
fn signs(name: &str) -> &'static str {
    match name {
        "ButtonA" => "A",
        "ButtonB" => "B",
        "ButtonX" => "X",
        "ButtonY" => "Y",
        "ButtonCross" => "X",
        "ButtonCircle" => "o",
        "ButtonSquare" => "q",
        "ButtonTriangle" => "t",
        "ButtonL1" => "L1",
        "ButtonR1" => "R1",
        "ButtonL2" => "L2",
        "ButtonR2" => "R2",
        "ButtonL3" => "L3",
        "ButtonR3" => "R3",
        "ButtonLB" => "LB",
        "ButtonRB" => "RB",
        "ButtonLT" => "LT",
        "ButtonRT" => "RT",
        "ButtonLS" => "LS",
        "ButtonRS" => "RS",
        "ButtonStart" | "ButtonOptions" => "=",
        "ButtonSelect" | "ButtonView" => "v",
        "ButtonShare" => "s",
        name if name.starts_with("Thumbstick1") => "L",
        name if name.starts_with("Thumbstick2") => "R",
        _ => "",
    }
}

/// How far a point is from a line.
fn off([x, y]: [f32; 2], [ax, ay, bx, by]: Stroke) -> f32 {
    let along = [bx - ax, by - ay];
    let long = (along[0] * along[0] + along[1] * along[1]).max(1e-9);
    let part = (((x - ax) * along[0] + (y - ay) * along[1]) / long).clamp(0.0, 1.0);
    (x - ax - along[0] * part).hypot(y - ay - along[1] * part)
}

/// How far inside a box with round corners a point is.
fn in_box([x, y]: [f32; 2], middle: [f32; 2], half: [f32; 2], round: f32) -> f32 {
    let dx = (x - middle[0]).abs() - half[0] + round;
    let dy = (y - middle[1]).abs() - half[1] + round;
    round - dx.max(0.0).hypot(dy.max(0.0)) - dx.max(dy).min(0.0)
}

/// The way a name ends in, as X and Y down.
fn way(name: &str) -> Option<[f32; 2]> {
    [
        ("Up", [0.0, -1.0]),
        ("Down", [0.0, 1.0]),
        ("Left", [-1.0, 0.0]),
        ("Right", [1.0, 0.0]),
    ]
    .into_iter()
    .find(|(end, _)| name.ends_with(end))
    .map(|(_, way)| way)
}

/// How far inside the white of a picture, and how far inside the whole of it, a point is.
fn inside(name: &str, at: [f32; 2]) -> [f32; 2] {
    const LINE: f32 = 0.034;
    let middle = [0.5, 0.5];
    if name.starts_with("Mouse") {
        let body = in_box(at, middle, [0.27, 0.42], 0.25);
        let edge = LINE - (body - LINE).abs();
        let split = LINE - off(at, [0.23, 0.45, 0.77, 0.45]).min(off(at, [0.5, 0.08, 0.5, 0.45]));
        let lit = match name {
            "MouseLeftButton" => (0.5 - at[0]).min(0.45 - at[1]),
            "MouseRightButton" => (at[0] - 0.5).min(0.45 - at[1]),
            _ => in_box(at, [0.5, 0.27], [0.06, 0.12], 0.06) + LINE,
        };
        return [edge.max(split.min(body)).max(lit.min(body)), body];
    }
    if name.starts_with("DPad") {
        let bar = |half: [f32; 2]| in_box(at, middle, half, 0.05);
        let body = bar([0.15, 0.43]).max(bar([0.43, 0.15]));
        let [x, y] = way(name).unwrap_or_default();
        let arm = in_box(at, [0.5 + x * 0.28, 0.5 + y * 0.28], [0.13, 0.13], 0.04);
        return [(LINE - (body - LINE).abs()).max(arm), body];
    }
    let shoulder = signs(name).len() == 2 && !name.ends_with(['3', 'S']);
    let body = if shoulder {
        in_box(at, middle, [0.46, 0.32], 0.14)
    } else {
        0.46 - (at[0] - 0.5).hypot(at[1] - 0.5)
    };
    let mut white = LINE - (body - LINE).abs();
    let signs = signs(name);
    let (wide, high) = if signs.len() == 2 {
        (0.17, 0.27)
    } else {
        (0.3, 0.34)
    };
    let from = 0.5 - (wide * signs.len() as f32 + 0.09 * (signs.len() - 1) as f32) / 2.0;
    for (index, letter) in signs.chars().enumerate() {
        let left = from + index as f32 * (wide + 0.09);
        if letter == 'o' {
            white = white.max(LINE - (0.18 - (at[0] - 0.5).hypot(at[1] - 0.5)).abs());
        }
        for [ax, ay, bx, by] in sign(letter) {
            let top = 0.5 - high / 2.0;
            let line = [
                left + ax * wide,
                top + ay * high,
                left + bx * wide,
                top + by * high,
            ];
            white = white.max(LINE - off(at, line));
        }
    }
    if name.starts_with("Thumbstick") {
        if let Some([x, y]) = way(name) {
            // An arrow head at the rim.
            let tip = [0.5 + x * 0.4, 0.5 + y * 0.4];
            for side in [-1.0, 1.0] {
                let end = [
                    tip[0] - x * 0.1 + y * side * 0.12,
                    tip[1] - y * 0.1 + x * side * 0.12,
                ];
                white = white.max(LINE - off(at, [tip[0], tip[1], end[0], end[1]]));
            }
        }
    }
    [white, body]
}

fn draw(name: &str) -> Image {
    let cover = |inside: f32| (inside * SIZE as f32 + 0.5).clamp(0.0, 1.0);
    Image::from_fn(SIZE, SIZE, |x, y| {
        let at = [x, y].map(|n| (n as f32 + 0.5) / SIZE as f32);
        let [white, body] = inside(name, at).map(cover);
        let alpha = white.max(body * 0.8);
        let mix = if alpha > 0.0 { white / alpha } else { 0.0 };
        let [r, g, b] = [0, 1, 2].map(|i| (DARK[i] + (WHITE[i] - DARK[i]) * mix).round() as u8);
        [r, g, b, (alpha * 255.0).round() as u8]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_picture_has_a_ground_and_white_on_it_and_none_is_anothers() {
        // What two kinds of gamepad call otherwise and have alike.
        const ALIKE: [&str; 3] = ["ButtonCross", "ButtonOptions", "ButtonView"];
        let mut seen: Vec<Image> = Vec::new();
        for (name, image) in GLYPHS.iter().zip(all().map(|(_, image)| image)) {
            let pixels = image.rgba().chunks(4);
            let white = pixels.clone().filter(|p| p[0] > 240 && p[3] > 240).count();
            let clear = pixels.filter(|p| p[3] == 0).count();
            assert!(white > 150 && clear > 100, "{name}: {white} {clear}");
            let copy = seen.iter().any(|other| other.rgba() == image.rgba());
            assert_eq!(copy, ALIKE.contains(name), "{name}");
            seen.push(image);
        }
    }
}
