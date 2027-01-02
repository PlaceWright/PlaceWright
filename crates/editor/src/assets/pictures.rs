//! The small pictures of the images among the assets. They are read and made small on threads
//! of their own, and only those that are in sight are asked for.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::SystemTime;

use egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use placewright_native::work::{runner, Job};
use placewright_pack::{image, Kind};

/// How many pixels a side of one is. They are all as large, so that one's place on the
/// graphics card can be given to another.
pub const SIDE: usize = 128;

/// How many are kept before the one that was seen longest ago makes room.
const MOST: usize = 256;

/// How many are made at a time. A large image takes a quarter of a gigabyte while it is read.
const AT_ONCE: usize = 2;

/// A file as it was: once it is changed it has another picture.
pub type Of = (PathBuf, u64, Option<SystemTime>);

enum Held {
    Coming,
    /// It is in this place.
    At(usize),
    /// It cannot be read.
    Not,
}

struct Place {
    texture: TextureHandle,
    of: Of,
    seen: u64,
}

pub struct Pictures {
    held: HashMap<Of, Held>,
    places: Vec<Place>,
    run: Box<dyn Fn(Job) + Send>,
    say: Sender<(Of, Option<Vec<u8>>)>,
    made: Receiver<(Of, Option<Vec<u8>>)>,
    /// Those asked for that no thread is at yet, the newest last.
    wanted: Vec<Of>,
    making: usize,
    /// Counts the window's pictures.
    now: u64,
}

impl Default for Pictures {
    fn default() -> Pictures {
        let (say, made) = mpsc::channel();
        Pictures {
            held: HashMap::new(),
            places: Vec::new(),
            run: runner("asset pictures"),
            say,
            made,
            wanted: Vec::new(),
            making: 0,
            now: 0,
        }
    }
}

impl Pictures {
    /// The picture of a file, if it is there. If not it is asked for, and comes later or never.
    pub fn get(&mut self, of: &Of) -> Option<TextureId> {
        match self.held.get(of) {
            Some(Held::At(at)) => {
                let place = &mut self.places[*at];
                place.seen = self.now;
                Some(place.texture.id())
            }
            Some(Held::Coming) => {
                // What is in sight still goes before what was scrolled past.
                if let Some(at) = self.wanted.iter().position(|one| one == of) {
                    let one = self.wanted.remove(at);
                    self.wanted.push(one);
                }
                None
            }
            Some(Held::Not) => None,
            None => {
                self.held.insert(of.clone(), Held::Coming);
                self.wanted.push(of.clone());
                None
            }
        }
    }

    /// Whether any is still to come.
    pub fn waits(&self) -> bool {
        self.making > 0 || !self.wanted.is_empty()
    }

    /// Takes those that were made, and has more made. Called once for each of the window's
    /// pictures.
    pub fn run(&mut self, ctx: &Context) {
        self.now += 1;
        while let Ok((of, pixels)) = self.made.try_recv() {
            self.making -= 1;
            let held = match pixels {
                Some(pixels) => Held::At(self.place(ctx, of.clone(), &pixels)),
                None => Held::Not,
            };
            self.held.insert(of, held);
        }
        while self.making < AT_ONCE {
            let Some(of) = self.wanted.pop() else { break };
            self.making += 1;
            let say = self.say.clone();
            (self.run)(Box::new(move || {
                let pixels = made(&of);
                // The editor may be closed by now.
                let _ = say.send((of, pixels));
            }));
        }
    }

    /// Puts a picture on the graphics card, in the place of an old one once there are many.
    fn place(&mut self, ctx: &Context, of: Of, pixels: &[u8]) -> usize {
        let picture = ColorImage::from_rgba_premultiplied([SIDE; 2], pixels);
        let seen = self.now;
        let oldest = (0..self.places.len()).min_by_key(|at| self.places[*at].seen);
        // One in sight stays.
        let oldest = oldest.filter(|at| self.places[*at].seen + 1 < seen);
        if let Some(at) = oldest.filter(|_| self.places.len() >= MOST) {
            let place = &mut self.places[at];
            place.texture.set(picture, TextureOptions::LINEAR);
            place.seen = seen;
            let old = std::mem::replace(&mut place.of, of);
            self.held.remove(&old);
            return at;
        }
        let texture = ctx.load_texture("asset", picture, TextureOptions::LINEAR);
        self.places.push(Place { texture, of, seen });
        self.places.len() - 1
    }
}

/// The small picture of a file, its alpha premultiplied.
fn made(of: &Of) -> Option<Vec<u8>> {
    let bytes = placewright_native::files::read(&of.0).ok()?;
    let (kind, bytes) = placewright_place::supply(&bytes).ok()?;
    let image = (kind == Kind::Image).then(|| image::decode(&bytes))?.ok()?;
    Some(small(
        image.width as usize,
        image.height as usize,
        &image.rgba,
    ))
}

/// An image made to fit the square, in the middle of it, each pixel the mean of those it
/// stands for. One that is smaller is made a whole number of times as large, its pixels sharp.
fn small(width: usize, height: usize, rgba: &[u8]) -> Vec<u8> {
    let mut made = vec![0; SIDE * SIDE * 4];
    let longest = width.max(height);
    if longest == 0 {
        return made;
    }
    let fit = |side: usize| match longest <= SIDE {
        true => side * (SIDE / longest),
        false => (side * SIDE / longest).max(1),
    };
    let (wide, high) = (fit(width), fit(height));
    let (left, top) = ((SIDE - wide) / 2, (SIDE - high) / 2);
    for y in 0..high {
        let rows = y * height / high..((y + 1) * height).div_ceil(high);
        for x in 0..wide {
            let columns = x * width / wide..((x + 1) * width).div_ceil(wide);
            let count = (rows.len() * columns.len()) as u64;
            let mut sum = [0u64; 4];
            for row in rows.clone() {
                for column in columns.clone() {
                    let at = (row * width + column) * 4;
                    let alpha = u64::from(rgba[at + 3]);
                    for channel in 0..3 {
                        sum[channel] += u64::from(rgba[at + channel]) * alpha;
                    }
                    sum[3] += alpha * 255;
                }
            }
            let at = ((top + y) * SIDE + left + x) * 4;
            for channel in 0..4 {
                made[at + channel] = (sum[channel] / (count * 255)) as u8;
            }
        }
    }
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_made_small_and_stands_in_the_middle() {
        // Twice as wide as high: red on the left, and nothing on the right.
        let (wide, high) = (4 * SIDE, 2 * SIDE);
        let pixel = |x: usize| {
            if x < wide / 2 {
                [255, 0, 0, 255]
            } else {
                [9, 9, 9, 0]
            }
        };
        let rgba: Vec<u8> = (0..high).flat_map(|_| (0..wide).flat_map(pixel)).collect();
        let made = small(wide, high, &rgba);
        let at = |x: usize, y: usize| &made[(y * SIDE + x) * 4..][..4];
        assert_eq!(at(0, SIDE / 2), [255, 0, 0, 255]);
        assert_eq!(
            at(SIDE - 1, SIDE / 2),
            [0; 4],
            "what is clear has no colour"
        );
        assert_eq!(at(0, SIDE / 4 - 1), [0; 4]);
        assert_eq!(at(0, SIDE / 4), [255, 0, 0, 255]);
        // A small one is made larger by a whole number, and its pixels stay as they are.
        let side = SIDE / 2 - 1;
        let made = small(side, side, &[255; 4].repeat(side * side));
        let filled = made.iter().filter(|byte| **byte == 255).count();
        assert_eq!(filled, 4 * (2 * side) * (2 * side));
        assert!(made.iter().all(|byte| [0, 255].contains(byte)));
    }
}
