//! Where the window was when a run ended, for the run that takes its place: a game started
//! again and again while it is written stays where its developer put it.

use std::path::Path;

use placewright_native::files;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowAttributes};

use crate::tool::Tile;

/// A window's place on the screen, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept {
    /// Where its top left is, where the system says.
    at: Option<(i32, i32)>,
    size: (u32, u32),
    maximized: bool,
}

impl Kept {
    /// Of a window as it is. None for one that is minimised, which is nowhere.
    pub fn of(window: &Window) -> Option<Kept> {
        let size = window.inner_size();
        if window.is_minimized() == Some(true) || size.width == 0 || size.height == 0 {
            return None;
        }
        Some(Kept {
            at: window.outer_position().ok().map(|at| (at.x, at.y)),
            size: (size.width, size.height),
            maximized: window.is_maximized(),
        })
    }

    /// What a file says. None where it says nothing, as before the first run has ended.
    pub fn read(file: &Path) -> Option<Kept> {
        Kept::parse(&std::fs::read_to_string(file).ok()?)
    }

    fn parse(text: &str) -> Option<Kept> {
        let mut words = text.split_whitespace();
        let size = (words.next()?.parse().ok()?, words.next()?.parse().ok()?);
        let maximized = words.next()? == "maximized";
        let at = match (words.next(), words.next()) {
            (Some(x), Some(y)) => Some((x.parse().ok()?, y.parse().ok()?)),
            _ => None,
        };
        Some(Kept {
            at,
            size,
            maximized,
        })
    }

    fn text(&self) -> String {
        let how = if self.maximized { "maximized" } else { "open" };
        let at = self.at.map(|(x, y)| format!(" {x} {y}"));
        let (wide, high) = self.size;
        format!("{wide} {high} {how}{}\n", at.unwrap_or_default())
    }

    pub fn write(&self, file: &Path) -> Result<(), String> {
        files::write(file, self.text().as_bytes())
    }

    /// A window to open there. It does not take the keyboard from the program that is typed
    /// in, which is where the game was changed. A display that is gone is not opened on.
    pub fn laid_on(
        &self,
        attributes: WindowAttributes,
        event_loop: &ActiveEventLoop,
    ) -> WindowAttributes {
        let (wide, high) = self.size;
        let attributes = attributes
            .with_active(false)
            .with_maximized(self.maximized)
            .with_inner_size(PhysicalSize::new(wide, high));
        let seen = self.at.filter(|at| {
            event_loop.available_monitors().any(|display| {
                let (from, size) = (display.position(), display.size());
                holds((from.x, from.y), (size.width, size.height), *at)
            })
        });
        match seen {
            Some((x, y)) => attributes.with_position(PhysicalPosition::new(x, y)),
            None => attributes,
        }
    }
}

/// What the frame of a window takes of its slot, across and down, in points.
const FRAME: (f64, f64) = (16.0, 40.0);

/// A window to open beside others on the first display, so that none covers another. It does
/// not take the keyboard.
pub fn tiled(
    attributes: WindowAttributes,
    event_loop: &ActiveEventLoop,
    tile: Tile,
) -> WindowAttributes {
    let attributes = attributes.with_active(false);
    let mut displays = event_loop.available_monitors();
    let Some(display) = (event_loop.primary_monitor()).or_else(|| displays.next()) else {
        return attributes;
    };
    let (from, size) = (display.position(), display.size());
    let (at, slot) = slot((from.x, from.y), (size.width, size.height), tile);
    let scale = display.scale_factor();
    let inner = |slot: u32, frame: f64| slot.saturating_sub((frame * scale) as u32).max(64);
    attributes
        .with_position(PhysicalPosition::new(at.0, at.1))
        .with_inner_size(PhysicalSize::new(
            inner(slot.0, FRAME.0),
            inner(slot.1, FRAME.1),
        ))
}

/// Where a tile's slot is on a display, and its size: in rows of three at most, each as wide
/// as it can be and no higher than it is wide. The bar along a display's bottom is left.
fn slot(from: (i32, i32), size: (u32, u32), tile: Tile) -> ((i32, i32), (u32, u32)) {
    let of = tile.of.max(1);
    let across = match of {
        1..=3 => of.max(2),
        4 => 2,
        _ => of.div_ceil(2),
    };
    let down = of.div_ceil(across);
    let usable = size.1 - size.1 / 16;
    let wide = size.0 / across;
    let high = (usable / down).min(wide);
    let (column, row) = (tile.number % across, tile.number / across);
    let at = |from: i32, by: u32| from.saturating_add(i32::try_from(by).unwrap_or(0));
    (
        (at(from.0, column * wide), at(from.1, row * high)),
        (wide, high),
    )
}

/// Whether enough of the top of a window at `at` is on a display to take hold of it by. A
/// window's edge may lie a little outside the display it fills.
fn holds(from: (i32, i32), size: (u32, u32), at: (i32, i32)) -> bool {
    const EDGE: i64 = 64;
    let inside = |from: i32, size: u32, at: i32| {
        let along = i64::from(at) - i64::from(from);
        (-EDGE..i64::from(size) - EDGE).contains(&along)
    };
    inside(from.0, size.0, at.0) && inside(from.1, size.1, at.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_windows_place_is_read_as_it_was_written() {
        for (at, maximized) in [(Some((-1900, 40)), false), (None, true)] {
            let kept = Kept {
                at,
                size: (1280, 720),
                maximized,
            };
            assert_eq!(Kept::parse(&kept.text()), Some(kept));
        }
        assert_eq!(Kept::parse(""), None);
        assert_eq!(Kept::parse("wide high open"), None);
    }

    #[test]
    fn windows_side_by_side_are_on_the_display_and_cover_none_of_each_other() {
        let (from, size) = ((-1920, 40), (1920, 1080));
        for of in 1..=8 {
            let all: Vec<_> = (0..of)
                .map(|number| slot(from, size, Tile { number, of }))
                .collect();
            for (n, ((x, y), (wide, high))) in all.iter().enumerate() {
                let (right, bottom) = (x + *wide as i32, y + *high as i32);
                assert!(*x >= -1920 && right <= 0 && *y >= 40 && bottom <= 1120);
                for ((other_x, other_y), _) in &all[n + 1..] {
                    assert!(*other_x >= right || *other_y >= bottom, "{n} of {of}");
                }
            }
        }
    }

    #[test]
    fn a_window_is_not_opened_on_a_display_that_is_gone() {
        let display = ((0, 0), (1920, 1080));
        assert!(holds(display.0, display.1, (100, 100)));
        // As a maximised window is on Windows.
        assert!(holds(display.0, display.1, (-8, -8)));
        assert!(!holds(display.0, display.1, (-1800, 100)));
        assert!(!holds(display.0, display.1, (1900, 100)));
        assert!(!holds(display.0, display.1, (100, 1070)));
    }
}
