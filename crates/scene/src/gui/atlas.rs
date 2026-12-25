//! The pictures of the letters drawn, packed into one texture.

use std::collections::HashMap;

use placewright_text::{Fonts, GlyphKey};

/// Where a glyph's picture lies in the atlas and round its pen.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Slot {
    pub at: [u32; 2],
    pub left: f32,
    pub top: f32,
    pub size: [u32; 2],
}

/// A row of the atlas.
struct Shelf {
    y: u32,
    height: u32,
    used: u32,
}

/// A picture the renderer has not been given.
pub(super) struct Patch {
    pub at: [u32; 2],
    pub size: [u32; 2],
    pub coverage: Vec<u8>,
}

/// The pictures of the letters drawn so far, packed into one texture.
pub(super) struct Atlas {
    pub size: u32,
    shelves: Vec<Shelf>,
    slots: HashMap<GlyphKey, Slot>,
    pub patches: Vec<Patch>,
    /// Whether a letter found no room.
    pub full: bool,
}

impl Atlas {
    pub fn new(size: u32) -> Atlas {
        Atlas {
            size,
            shelves: Vec::new(),
            slots: HashMap::new(),
            patches: Vec::new(),
            full: false,
        }
    }

    fn room(&mut self, [width, height]: [u32; 2]) -> Option<[u32; 2]> {
        let fits = |shelf: &&mut Shelf| {
            height <= shelf.height
                && shelf.height <= height + height / 4 + 2
                && shelf.used + width <= self.size
        };
        if let Some(shelf) = self.shelves.iter_mut().find(fits) {
            let at = [shelf.used, shelf.y];
            shelf.used += width;
            return Some(at);
        }
        let y = self
            .shelves
            .last()
            .map_or(0, |shelf| shelf.y + shelf.height);
        if y + height > self.size || width > self.size {
            return None;
        }
        self.shelves.push(Shelf {
            y,
            height,
            used: width,
        });
        Some([0, y])
    }

    pub fn slot(&mut self, fonts: &mut Fonts, key: GlyphKey) -> Slot {
        if let Some(slot) = self.slots.get(&key) {
            return *slot;
        }
        let image = fonts.raster(&key);
        let mut slot = Slot {
            left: image.left as f32,
            top: image.top as f32,
            ..Slot::default()
        };
        if image.width > 0 && image.height > 0 {
            // A clear texel all round, so that no letter shows in another's edge.
            let size = [image.width + 2, image.height + 2];
            let Some(at) = self.room(size) else {
                self.full = true;
                return Slot::default();
            };
            let mut coverage = vec![0; (size[0] * size[1]) as usize];
            for (row, line) in image.coverage.chunks(image.width as usize).enumerate() {
                let start = (row + 1) * size[0] as usize + 1;
                coverage[start..start + line.len()].copy_from_slice(line);
            }
            self.patches.push(Patch { at, size, coverage });
            slot.at = [at[0] + 1, at[1] + 1];
            slot.size = [image.width, image.height];
        }
        self.slots.insert(key, slot);
        slot
    }
}
