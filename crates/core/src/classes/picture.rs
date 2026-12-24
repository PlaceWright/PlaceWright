//! The pixels of an image a script draws on: an `EditableImage`'s.
//!
//! It is kept by the tree's [`Made`](crate::made::Made) under a name that content gives,
//! as a mesh is. It remembers where it was changed, so that what shows it copies only
//! that.

use std::cell::{Cell, Ref, RefCell};
use std::collections::VecDeque;

/// The most pixels a side such an image has, as Roblox documents.
pub const MOST_SIDE: u32 = 1024;

/// How many changes are remembered apart. Of more, the oldest are taken together.
const REMEMBERED: usize = 256;

/// A rectangle of pixels, by its top left one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub at: [u32; 2],
    pub size: [u32; 2],
}

impl Area {
    pub fn pixels(&self) -> u64 {
        u64::from(self.size[0]) * u64::from(self.size[1])
    }

    /// The column and the row past its last.
    pub fn end(&self) -> [u32; 2] {
        [0, 1].map(|axis| self.at[axis] + self.size[axis])
    }

    /// The smallest that holds both.
    pub fn with(&self, other: &Area) -> Area {
        let at = [0, 1].map(|axis| self.at[axis].min(other.at[axis]));
        let end = [0, 1].map(|axis| self.end()[axis].max(other.end()[axis]));
        Area {
            at,
            size: [0, 1].map(|axis| end[axis] - at[axis]),
        }
    }
}

/// An image a script draws on: rows from the top of red, green, blue and alpha, the
/// colour in sRGB and the alpha straight.
#[derive(Debug)]
pub struct Canvas {
    size: [u32; 2],
    rgba: RefCell<Vec<u8>>,
    /// Counts up by one for each change.
    serial: Cell<u64>,
    /// The last changes, each with the count it made.
    changes: RefCell<VecDeque<(u64, Area)>>,
}

impl Canvas {
    /// An image of these pixels, or `None` if they do not fill it or it is too large.
    pub fn new(size: [u32; 2], rgba: Vec<u8>) -> Option<Canvas> {
        let is_side = |side: &u32| (1..=MOST_SIDE).contains(side);
        let fits =
            size.iter().all(is_side) && rgba.len() == size[0] as usize * size[1] as usize * 4;
        fits.then(|| Canvas {
            size,
            rgba: RefCell::new(rgba),
            serial: Cell::new(1),
            changes: RefCell::default(),
        })
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// The whole of it.
    pub fn area(&self) -> Area {
        Area {
            at: [0; 2],
            size: self.size,
        }
    }

    pub fn rgba(&self) -> Ref<'_, Vec<u8>> {
        self.rgba.borrow()
    }

    /// Changes pixels, all of them inside `areas`.
    pub fn change(&self, areas: &[Area], with: impl FnOnce(&mut [u8])) {
        with(&mut self.rgba.borrow_mut());
        let mut changes = self.changes.borrow_mut();
        for area in areas.iter().filter(|area| area.pixels() > 0) {
            self.serial.set(self.serial.get() + 1);
            let mut noted = (self.serial.get(), *area);
            // Drawn over the last again, as a brush that stays does.
            if let Some((_, last)) = changes.back().copied() {
                let both = last.with(area);
                if both == last || both == *area {
                    changes.pop_back();
                    noted.1 = both;
                }
            }
            changes.push_back(noted);
            if changes.len() > REMEMBERED {
                let oldest = changes.pop_front();
                if let (Some((_, oldest)), Some((_, next))) = (oldest, changes.front_mut()) {
                    *next = next.with(&oldest);
                }
            }
        }
    }

    /// Counts up with each change.
    pub fn serial(&self) -> u64 {
        self.serial.get()
    }

    /// What holds every change after this count: a few areas, or the one round them
    /// where that is less to copy.
    pub fn since(&self, serial: u64) -> Vec<Area> {
        let changes = self.changes.borrow();
        let late = changes.iter().filter(|(when, _)| *when > serial);
        let areas: Vec<Area> = late.map(|(_, area)| *area).collect();
        let round = areas.iter().copied().reduce(|a, b| a.with(&b));
        match round {
            Some(round) if round.pixels() <= areas.iter().map(Area::pixels).sum() => vec![round],
            _ => areas,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: u32, y: u32, width: u32, height: u32) -> Area {
        Area {
            at: [x, y],
            size: [width, height],
        }
    }

    #[test]
    fn it_remembers_where_it_was_changed() {
        let canvas = Canvas::new([64, 64], vec![0; 64 * 64 * 4]).unwrap();
        let first = canvas.serial();
        assert!(canvas.since(first).is_empty());
        canvas.change(&[area(0, 0, 2, 2)], |_| {});
        let second = canvas.serial();
        canvas.change(&[area(60, 60, 2, 2)], |_| {});
        assert_eq!(
            canvas.since(first),
            [area(0, 0, 2, 2), area(60, 60, 2, 2)],
            "what lies far apart is not taken together"
        );
        assert_eq!(canvas.since(second), [area(60, 60, 2, 2)]);
        canvas.change(&[area(60, 60, 4, 4)], |_| {});
        assert_eq!(canvas.since(second), [area(60, 60, 4, 4)]);
        for x in 0..60 {
            canvas.change(&[area(x, 0, 4, 64)], |_| {});
        }
        assert_eq!(canvas.since(first), [area(0, 0, 64, 64)]);
    }

    #[test]
    fn what_is_forgotten_is_still_covered() {
        let canvas = Canvas::new([1024, 4], vec![0; 1024 * 16]).unwrap();
        let first = canvas.serial();
        for x in 0..1000 {
            canvas.change(&[area(x, x % 3, 1, 1)], |_| {});
        }
        let areas = canvas.since(first);
        assert!(areas.len() <= REMEMBERED);
        let covered = |x: u32| {
            let holds = |area: &Area| {
                (area.at[0]..area.end()[0]).contains(&x)
                    && (area.at[1]..area.end()[1]).contains(&(x % 3))
            };
            areas.iter().any(holds)
        };
        assert!((0..1000).all(covered));
    }

    #[test]
    fn one_too_large_is_refused() {
        assert!(Canvas::new([1025, 1], vec![0; 1025 * 4]).is_none());
        assert!(Canvas::new([0, 1], Vec::new()).is_none());
        assert!(Canvas::new([2, 2], vec![0; 15]).is_none());
    }
}
