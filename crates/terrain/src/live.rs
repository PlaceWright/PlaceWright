//! The grid of a terrain in a running place.

use std::rc::Rc;

use crate::far::Far;
use crate::{DecodeError, Grid, Slots, SlotsError, NEW_PLACE_COLORS};

/// The voxels of a terrain in a running place, shared by everything that reads or
/// writes them.
///
/// A place file gives the voxels as bytes, in `Terrain.SmoothGrid`. Once running, the
/// voxels here are the truth: a write changes this grid and leaves the bytes as they
/// were. Whoever reads the instance hands over the bytes it finds with
/// [`Live::sync`], which reads them only when they are bytes not seen before, so a
/// new value of the property still replaces the grid.
#[derive(Debug, Default)]
pub struct Live {
    grid: Grid,
    /// The bytes last read.
    source: Option<Rc<[u8]>>,
    /// The grid as bytes, and the revision they were made at.
    encoded: Option<(u64, Rc<[u8]>)>,
    /// Why the bytes last read could not be, until it is taken.
    error: Option<DecodeError>,
    /// The material slots, and a number that grows each time they change.
    slots: Slots,
    slots_revision: u64,
    /// The `Materials` bytes last read, and the bytes last made from the slots.
    slots_source: Option<Rc<[u8]>>,
    slots_made: Option<Rc<[u8]>>,
    slots_error: Option<SlotsError>,
    /// On a client that is streamed its terrain: what it knows of the chunks too far
    /// off for it to hold, to be drawn and nothing else.
    far: Far,
}

impl Live {
    /// The voxels.
    pub fn grid(&self) -> &Grid {
        &self.grid
    }

    /// The voxels, to write to.
    pub fn grid_mut(&mut self) -> &mut Grid {
        &mut self.grid
    }

    /// Takes the property's bytes. Bytes handed over before, or got from
    /// [`Live::bytes`], change nothing. New ones replace the grid, and only the
    /// chunks that differ count as changed; bytes that cannot be read empty it.
    pub fn sync(&mut self, bytes: &Rc<[u8]>) {
        let known = |kept: &Rc<[u8]>| Rc::ptr_eq(kept, bytes);
        if self.source.as_ref().is_some_and(known)
            || self.encoded.as_ref().is_some_and(|kept| known(&kept.1))
        {
            return;
        }
        self.source = Some(Rc::clone(bytes));
        match Grid::decode(bytes) {
            Ok(grid) => self.grid.assign(grid),
            Err(error) => {
                self.grid.clear();
                self.error = Some(error);
            }
        }
    }

    /// The grid as a place file stores it. The bytes are made again only after the
    /// grid has changed.
    pub fn bytes(&mut self) -> Rc<[u8]> {
        let revision = self.grid.revision();
        if let Some((made, bytes)) = &self.encoded {
            if *made == revision && self.grid.changed_since(*made).next().is_none() {
                return Rc::clone(bytes);
            }
        }
        let bytes: Rc<[u8]> = self.grid.encode().into();
        self.encoded = Some((revision, Rc::clone(&bytes)));
        bytes
    }

    /// Why the bytes last handed over could not be read, once.
    pub fn take_error(&mut self) -> Option<DecodeError> {
        self.error.take()
    }

    /// What a client that is streamed its terrain knows of the chunks it does not hold.
    /// Only drawing reads it: nothing collides with them, and no script sees them.
    pub fn far(&self) -> &Far {
        &self.far
    }

    /// The same, to take in what the server sent.
    pub fn far_mut(&mut self) -> &mut Far {
        &mut self.far
    }

    // ----- Material slots -----

    /// The material slots.
    pub fn slots(&self) -> &Slots {
        &self.slots
    }

    /// A number that grows each time the slots change.
    pub fn slots_revision(&self) -> u64 {
        self.slots_revision
    }

    /// Takes the `Materials` property's bytes. Bytes handed over before, or got from
    /// [`Live::slots_bytes`], change nothing; new ones replace the slots. No bytes, as
    /// in a place saved before slots, are the defaults in the colours `colors` gives,
    /// `MaterialColors`', or Studio's if it gives none. Bytes that cannot be read are
    /// the defaults too.
    pub fn sync_slots(&mut self, bytes: &Rc<[u8]>, colors: impl FnOnce() -> Option<[[u8; 3]; 21]>) {
        if bytes.is_empty() {
            self.slots_source = None;
            let colors = colors().unwrap_or(NEW_PLACE_COLORS);
            self.set_slots(Slots::with_colors(colors));
            return;
        }
        let known = |kept: &Rc<[u8]>| Rc::ptr_eq(kept, bytes);
        if self.slots_source.as_ref().is_some_and(known)
            || self.slots_made.as_ref().is_some_and(known)
        {
            return;
        }
        self.slots_source = Some(Rc::clone(bytes));
        let slots = match Slots::decode(bytes) {
            Ok(slots) => slots,
            Err(error) => {
                self.slots_error = Some(error);
                Slots::default()
            }
        };
        self.set_slots(slots);
    }

    /// Replaces the slots, as a script changing one does. Write
    /// [`Live::slots_bytes`] to `Materials` after, so the place holds them.
    pub fn set_slots(&mut self, slots: Slots) {
        if slots == self.slots {
            return;
        }
        self.grid.set_bases(slots.bases());
        self.slots = slots;
        self.slots_revision += 1;
        self.slots_made = None;
    }

    /// The slots as `Terrain.Materials` stores them.
    pub fn slots_bytes(&mut self) -> Rc<[u8]> {
        if let Some(made) = &self.slots_made {
            return Rc::clone(made);
        }
        let bytes: Rc<[u8]> = self.slots.encode().into();
        self.slots_made = Some(Rc::clone(&bytes));
        bytes
    }

    /// Why the slots last handed over could not be read, once.
    pub fn take_slots_error(&mut self) -> Option<SlotsError> {
        self.slots_error.take()
    }
}
