//! The grid of a terrain in a running place.

use std::rc::Rc;

use crate::{DecodeError, Grid};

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
}
