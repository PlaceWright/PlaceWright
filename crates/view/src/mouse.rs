//! Where the pointer is, and where it is held while scripts ask for it to be.

use placewright_script::{MouseBehavior, Runtime};

/// The pointer as the game is told of it, in the game's pixels from the picture's top
/// left. The
/// host carries out the hold: what it does to the real pointer is its own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mouse {
    at: [f32; 2],
    held_at: Option<[f32; 2]>,
    centred: bool,
}

impl Mouse {
    /// Where the pointer is reported to be: where it was last seen, or where it is
    /// held.
    pub fn at(&self) -> [f32; 2] {
        self.at
    }

    /// Where it is held, if scripts ask for it to be.
    pub fn held_at(&self) -> Option<[f32; 2]> {
        self.held_at
    }

    /// Whether it is held at the middle of the picture, where the mouse aims and the
    /// arrow does not show.
    pub fn centred(&self) -> bool {
        self.centred
    }

    /// The real pointer was seen at `to`. A held one stays where it is.
    pub fn moved(&mut self, to: [f32; 2]) {
        if self.held_at.is_none() {
            self.at = to;
        }
    }

    /// Holds or frees the pointer as the game's scripts last asked, once a frame, and says
    /// how; `middle` is the picture's. The core menu is pressed with a free pointer,
    /// whatever the game made of it.
    pub fn follow_game(
        &mut self,
        runtime: &Runtime,
        menu_open: bool,
        middle: [f32; 2],
    ) -> MouseBehavior {
        let behavior = if menu_open {
            MouseBehavior::Default
        } else {
            runtime.mouse_behavior()
        };
        self.follow(behavior, middle);
        behavior
    }

    /// Holds or frees the pointer as asked. Returns where it is held.
    pub fn follow(&mut self, behavior: MouseBehavior, middle: [f32; 2]) -> Option<[f32; 2]> {
        self.centred = behavior == MouseBehavior::LockCenter;
        self.held_at = match behavior {
            MouseBehavior::Default => None,
            // Asked each frame, as the picture may have changed size.
            MouseBehavior::LockCenter => Some(middle),
            // Where it was when it was first held, by either way of holding it.
            MouseBehavior::LockCurrentPosition => Some(self.held_at.unwrap_or(self.at)),
        };
        self.at = self.held_at.unwrap_or(self.at);
        self.held_at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_pointer_stays_where_it_was_first_held() {
        let mut mouse = Mouse::default();
        mouse.moved([10.0, 20.0]);
        assert_eq!(mouse.follow(MouseBehavior::Default, [50.0, 50.0]), None);
        let here = MouseBehavior::LockCurrentPosition;
        assert_eq!(mouse.follow(here, [50.0, 50.0]), Some([10.0, 20.0]));
        // Held, it does not move with the mouse.
        mouse.moved([30.0, 30.0]);
        assert_eq!(mouse.follow(here, [50.0, 50.0]), Some([10.0, 20.0]));
        assert_eq!(mouse.at(), [10.0, 20.0]);
        // At the middle it follows the picture's size, and stays there when held where
        // it is after that.
        let middle = MouseBehavior::LockCenter;
        assert_eq!(mouse.follow(middle, [50.0, 50.0]), Some([50.0, 50.0]));
        assert_eq!(mouse.follow(middle, [60.0, 40.0]), Some([60.0, 40.0]));
        assert!(mouse.centred());
        assert_eq!(mouse.follow(here, [1.0, 1.0]), Some([60.0, 40.0]));
        assert!(!mouse.centred());
        // Freed, it moves on from there.
        assert_eq!(mouse.follow(MouseBehavior::Default, [1.0, 1.0]), None);
        assert_eq!(mouse.at(), [60.0, 40.0]);
        mouse.moved([3.0, 4.0]);
        assert_eq!(mouse.at(), [3.0, 4.0]);
    }
}
