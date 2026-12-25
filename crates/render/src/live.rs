//! An image that changes as the game runs, on the device: only what changed of it is
//! made ready and written, in it and in each smaller copy of it.

use crate::image::Pixels;
use crate::{Image, MapKind};

/// The smaller copies of an image that changes, kept so that a change is worked out from
/// what is round it and not from the whole image.
#[derive(Clone, Debug)]
pub struct LiveImage {
    kind: Option<MapKind>,
    size: [u32; 2],
    smaller: Vec<Image>,
}

/// New pixels for a rectangle of one copy of an image, as the device holds them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    /// How many times the copy is halved.
    pub(crate) level: u32,
    pub(crate) at: [u32; 2],
    pub(crate) size: [u32; 2],
    pub(crate) bytes: Vec<u8>,
}

impl Patch {
    /// How many bytes it writes.
    pub fn bytes(&self) -> usize {
        self.bytes.len()
    }
}

impl LiveImage {
    /// An image of this size, held as `kind` over a mesh, or `None` anywhere else. It
    /// is given its pixels with the first [`patch`](Self::patch), of the whole of it.
    pub fn new(kind: Option<MapKind>, size: [u32; 2]) -> LiveImage {
        let size = size.map(|side| side.max(1));
        let mut smaller = Vec::new();
        let mut next = size;
        while next != [1, 1] {
            next = next.map(|side| (side / 2).max(1));
            smaller.push(Image::from_fn(next[0], next[1], |_, _| [0; 4]));
        }
        LiveImage {
            kind,
            size,
            smaller,
        }
    }

    pub fn kind(&self) -> Option<MapKind> {
        self.kind
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// How many copies there are, itself among them.
    pub(crate) fn levels(&self) -> u32 {
        self.smaller.len() as u32 + 1
    }

    /// What to write on the device now that the rectangle of `size` from `at` has
    /// changed in the image, all of whose pixels are `rgba`.
    pub fn patch(&mut self, rgba: &[u8], at: [u32; 2], size: [u32; 2]) -> Vec<Patch> {
        let shows_alpha = matches!(self.kind, None | Some(MapKind::Over | MapKind::Cut));
        let kept = self.kind.map_or(4, MapKind::bytes);
        let whole = Pixels {
            size: self.size,
            rgba,
        };
        let mut low = at;
        let mut high = [0, 1].map(|axis| (at[axis] + size[axis]).min(self.size[axis]));
        let mut patches = Vec::new();
        for level in 0..=self.smaller.len() {
            if level > 0 {
                let (larger, rest) = self.smaller.split_at_mut(level - 1);
                let from = larger.last().map_or(whole, Image::view);
                let Some(to) = rest.first_mut() else {
                    break;
                };
                low = low.map(|n| n / 2);
                high = [high[0].div_ceil(2), high[1].div_ceil(2)];
                high = [high[0].min(to.width()), high[1].min(to.height())];
                let wide = to.width() as usize;
                for y in low[1]..high[1] {
                    for x in low[0]..high[0] {
                        let at = (y as usize * wide + x as usize) * 4;
                        let pixel = from.of_four(x, y, shows_alpha);
                        to.rgba_mut()[at..at + 4].copy_from_slice(&pixel);
                    }
                }
            }
            // The last column of an odd image is in no pixel of the next.
            if low[0] >= high[0] || low[1] >= high[1] {
                break;
            }
            let copy = match level {
                0 => whole,
                _ => self.smaller[level - 1].view(),
            };
            // A clear pixel shows the colour of those beside it.
            let round = u32::from(shows_alpha);
            let first = low.map(|n| n.saturating_sub(round));
            let end = [0, 1].map(|axis| (high[axis] + round).min(copy.size[axis]));
            let size = [0, 1].map(|axis| end[axis] - first[axis]);
            let mut bytes = Vec::with_capacity(size[0] as usize * size[1] as usize * kept);
            for y in first[1]..end[1] {
                for x in first[0]..end[0] {
                    let pixel = if shows_alpha {
                        copy.bled(x, y)
                    } else {
                        copy.at(x, y)
                    };
                    bytes.extend_from_slice(&pixel[..kept]);
                }
            }
            patches.push(Patch {
                level: level as u32,
                at: first,
                size,
                bytes,
            });
        }
        patches
    }

    /// What to write for the next picture of a video, all of whose pixels are `rgba` and
    /// opaque. It is far quicker than [`patch`](Self::patch) of the whole: each smaller
    /// copy is the plain mean of the one before, which a moving picture hides. An image
    /// is given its pixels one way or the other, never both.
    pub fn film(&mut self, rgba: &[u8]) -> Vec<Patch> {
        let level = |level: usize, size: [u32; 2], bytes: &[u8]| Patch {
            level: level as u32,
            at: [0; 2],
            size,
            bytes: bytes.to_vec(),
        };
        let mut patches = vec![level(0, self.size, rgba)];
        for at in 0..self.smaller.len() {
            let (larger, rest) = self.smaller.split_at_mut(at);
            let (size, from) = match larger.last() {
                Some(larger) => ([larger.width(), larger.height()], larger.rgba()),
                None => (self.size, rgba),
            };
            let to = &mut rest[0];
            halve(size, from, to);
            patches.push(level(at + 1, [to.width(), to.height()], to.rgba()));
        }
        patches
    }
}

/// Makes each pixel of `to` the mean of the four of a larger image that it stands for.
fn halve([width, height]: [u32; 2], from: &[u8], to: &mut Image) {
    let row = width as usize * 4;
    let wide = to.width() as usize * 4;
    let across = if width > 1 { 4 } else { 0 };
    for (y, to) in to.rgba_mut().chunks_exact_mut(wide).enumerate() {
        let above = y * 2 * row;
        let below = if height > 1 { above + row } else { above };
        let (above, below) = (&from[above..above + row], &from[below..below + row]);
        for (x, pixel) in to.chunks_exact_mut(4).enumerate() {
            let at = x * 8;
            for (channel, to) in pixel.iter_mut().enumerate() {
                let one = |line: &[u8], at: usize| u32::from(line[at + channel]);
                let sum = one(above, at)
                    + one(above, at + across)
                    + one(below, at)
                    + one(below, at + across);
                *to = ((sum + 2) / 4) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes patches as the device does.
    fn write(levels: &mut [(u32, Vec<u8>)], patches: &[Patch], kept: usize) {
        for patch in patches {
            let (wide, to) = &mut levels[patch.level as usize];
            let row = patch.size[0] as usize * kept;
            for (y, from) in patch.bytes.chunks_exact(row).enumerate() {
                let at = (patch.at[1] as usize + y) * *wide as usize + patch.at[0] as usize;
                to[at * kept..at * kept + row].copy_from_slice(from);
            }
        }
    }

    /// An image changed bit by bit is on the device what it would be given whole.
    #[test]
    fn a_patched_image_is_as_one_given_whole() {
        for kind in [None, Some(MapKind::Over), Some(MapKind::Grey)] {
            for size in [[32, 32], [33, 7], [1, 9]] {
                let kept = kind.map_or(4, MapKind::bytes);
                let mut live = LiveImage::new(kind, size);
                let mut rgba = vec![0u8; (size[0] * size[1] * 4) as usize];
                let mut held = vec![(size[0], vec![0; rgba.len() / 4 * kept])];
                for copy in &live.smaller {
                    let bytes = (copy.width() * copy.height()) as usize * kept;
                    held.push((copy.width(), vec![0; bytes]));
                }
                write(&mut held, &live.patch(&rgba, [0; 2], size), kept);
                for (at, side) in [([3, 2], [5, 3]), ([32, 6], [1, 1]), ([0, 0], [1, 7])] {
                    let at = [at[0].min(size[0] - 1), at[1].min(size[1] - 1)];
                    let side = [side[0].min(size[0] - at[0]), side[1].min(size[1] - at[1])];
                    for y in at[1]..at[1] + side[1] {
                        for x in at[0]..at[0] + side[0] {
                            let place = ((y * size[0] + x) * 4) as usize;
                            let pixel = [(x * 40) as u8, 200, (y * 9) as u8, 90 + x as u8];
                            rgba[place..place + 4].copy_from_slice(&pixel);
                        }
                    }
                    write(&mut held, &live.patch(&rgba, at, side), kept);
                }
                let mut whole = held.clone();
                for (_, bytes) in &mut whole {
                    bytes.fill(7);
                }
                let mut anew = LiveImage::new(kind, size);
                write(&mut whole, &anew.patch(&rgba, [0; 2], size), kept);
                assert_eq!(held, whole, "{kind:?} {size:?}");
            }
        }
    }

    #[test]
    fn a_video_fills_every_copy() {
        for size in [[4, 4], [5, 3], [1, 6], [1, 1]] {
            let mut live = LiveImage::new(None, size);
            let rgba = [200, 100, 50, 255].repeat((size[0] * size[1]) as usize);
            let patches = live.film(&rgba);
            assert_eq!(patches.len() as u32, live.levels());
            for patch in &patches {
                let pixels = (patch.size[0] * patch.size[1]) as usize;
                assert_eq!(patch.bytes, rgba[..4].repeat(pixels), "{size:?}");
            }
        }
        let mut live = LiveImage::new(None, [2, 2]);
        let rgba = [[0; 4], [100; 4], [200; 4], [255; 4]].concat();
        assert_eq!(live.film(&rgba)[1].bytes, [139; 4]);
    }

    #[test]
    fn a_small_change_writes_little() {
        let mut live = LiveImage::new(None, [1024, 1024]);
        let rgba = vec![255; 1024 * 1024 * 4];
        let bytes = |patches: Vec<Patch>| patches.iter().map(Patch::bytes).sum::<usize>();
        assert!(bytes(live.patch(&rgba, [0; 2], [1024; 2])) > 5_000_000);
        assert!(bytes(live.patch(&rgba, [500; 2], [16; 2])) < 4_000);
    }
}
