//! When the world can be shown, and how far along it is until then.

use placewright_client::Client;

use crate::join::Step;
use crate::WorldView;

/// How long the loading screen waits for the images the world names before it shows
/// the world without them, in seconds from when the player is let in.
pub(crate) const IMAGE_WAIT: f64 = 15.0;

/// The wait, once the player is let in, for a world that can be shown.
#[derive(Clone, Copy, Debug)]
pub struct Loading {
    let_in: f64,
    /// The most pieces seen waiting at once, against which the share done is
    /// measured: chunks of the terrain to be meshed or to have their body built, and
    /// what the renderer readies.
    terrain_most: usize,
    graphics_most: usize,
}

/// What a world still waits for.
struct Waits {
    /// Whether the game shows a screen of its own, or none, and waits only for a
    /// renderer that can draw.
    removed: bool,
    /// Whether the server has told of nothing yet.
    empty: bool,
    images: usize,
    images_asked: usize,
    /// Whether the client's steps are held, or were as the last frame began: the first
    /// steps after the terrain is built make the physics take in its body, and are run
    /// before the world is shown.
    held: bool,
    terrain: usize,
    graphics: usize,
}

impl Loading {
    /// The player was let in at `now`, in seconds on the host's clock.
    pub fn new(now: f64) -> Loading {
        Loading {
            let_in: now,
            terrain_most: 0,
            graphics_most: 0,
        }
    }

    /// After a frame of `view`: the step the loading screen shows and how much of it
    /// is done, if that is known; or `None` once the world can be shown. It can once
    /// the world has come, and so have its images, or they have been waited for long
    /// enough, the terrain is meshed and its body built, so the world can move, and
    /// the renderer has nothing left to ready. A game that removes the screen waits for
    /// the renderer alone.
    pub fn look(
        &mut self,
        client: &Client,
        view: &WorldView,
        now: f64,
    ) -> Option<(Step, Option<f32>)> {
        self.step(
            Waits {
                removed: client.removes_loading_screen(now - self.let_in),
                empty: client.replicated() == 0,
                images: view.images_left(),
                images_asked: view.images.as_ref().map_or(0, |images| images.asked()),
                held: view.held() || client.holds_steps(),
                terrain: view.terrain_left(client),
                graphics: view.graphics_left(),
            },
            now,
        )
    }

    fn step(&mut self, waits: Waits, now: f64) -> Option<(Step, Option<f32>)> {
        let done = |left: usize, of: usize| Some(1.0 - left as f32 / of.max(1) as f32);
        if waits.removed && waits.graphics == 0 && !waits.empty {
            return None;
        }
        let images = waits.images > 0 && now - self.let_in <= IMAGE_WAIT;
        Some(if images && waits.images_asked > 0 {
            (Step::LoadingWorld, done(waits.images, waits.images_asked))
        } else if waits.held || waits.terrain > 0 {
            self.terrain_most = self.terrain_most.max(waits.terrain);
            (
                Step::BuildingTerrain,
                done(waits.terrain, self.terrain_most),
            )
        } else if waits.graphics > 0 {
            self.graphics_most = self.graphics_most.max(waits.graphics);
            (
                Step::PreparingGraphics,
                done(waits.graphics, self.graphics_most),
            )
        } else if waits.empty {
            (Step::LoadingWorld, None)
        } else {
            return None;
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const READY: Waits = Waits {
        removed: false,
        empty: false,
        images: 0,
        images_asked: 8,
        held: false,
        terrain: 0,
        graphics: 0,
    };

    #[test]
    fn a_world_is_waited_for_piece_by_piece() {
        let mut loading = Loading::new(10.0);
        let mut at = |waits: Waits, now: f64| loading.step(waits, now);
        let half = Some(0.5);
        let empty = Waits {
            empty: true,
            ..READY
        };
        assert_eq!(at(empty, 10.0), Some((Step::LoadingWorld, None)));
        let images = || Waits { images: 4, ..READY };
        assert_eq!(at(images(), 25.0), Some((Step::LoadingWorld, half)));
        // An image that never comes does not hold the world back for ever.
        assert_eq!(at(images(), 25.1), None);
        let terrain = |terrain: usize| Waits { terrain, ..READY };
        let building = |share| Some((Step::BuildingTerrain, Some(share)));
        assert_eq!(at(terrain(6), 11.0), building(0.0));
        assert_eq!(at(terrain(3), 11.0), building(0.5));
        // The steps held while it was built are run before the world is shown.
        let held = Waits {
            held: true,
            ..READY
        };
        assert_eq!(at(held, 11.0), building(1.0));
        let graphics = |graphics: usize| Waits { graphics, ..READY };
        assert_eq!(
            at(graphics(2), 11.0),
            Some((Step::PreparingGraphics, Some(0.0)))
        );
        assert_eq!(at(graphics(1), 11.0), Some((Step::PreparingGraphics, half)));
        assert_eq!(at(READY, 11.0), None);
        // A game that removed the screen is shown while its images still come.
        let removed = |graphics: usize| Waits {
            removed: true,
            graphics,
            ..images()
        };
        assert!(at(removed(1), 11.0).is_some());
        assert_eq!(at(removed(0), 11.0), None);
    }
}
