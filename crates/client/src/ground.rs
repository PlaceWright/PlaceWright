//! The body of the client's terrain: who builds it, and how a host spreads the building
//! over its frames.

use crate::Client;

/// Who builds the body of the client's terrain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ground {
    /// The steps, as a game server's do: the host has not asked to.
    Steps,
    /// The host, and it has not yet been built whole.
    Building,
    /// The host, and it has been built whole once.
    Built,
}

impl Client {
    /// Builds the body of the terrain the server has sent so far, which the steps
    /// stand characters on and cast rays through, for as long as `more` says so,
    /// asked before each chunk. Returns how many chunks still wait; one that waits
    /// has no ground yet.
    ///
    /// A large terrain takes seconds to build, so a host spreads it over its frames
    /// under a budget of its own clock, calling this before each
    /// [`frame`](Self::frame). From its first call the building is the host's, and
    /// until the terrain has first been built whole a frame runs no steps: the world
    /// stands still, under the loading screen, rather than a character falling
    /// through ground that is not there yet. A host that never calls it has the steps
    /// build the terrain, as a game server's do.
    pub fn build_terrain(&mut self, more: &mut dyn FnMut() -> bool) -> usize {
        let waiting = {
            let model = self.runtime.model().borrow();
            let mut world = self.world.borrow_mut();
            if self.ground == Ground::Steps {
                world.leave_terrain_to_host();
                self.ground = Ground::Building;
            }
            world.build_terrain(&model, more)
        };
        if self.ground == Ground::Building
            && waiting == 0
            && self.world.borrow().terrain_chunk_builds() > 0
        {
            self.ground = Ground::Built;
        }
        waiting
    }

    /// How many chunks of the terrain's body wait to be built, as of the last
    /// [`build_terrain`](Self::build_terrain) or step.
    pub fn terrain_waiting(&self) -> usize {
        self.world.borrow().terrain_chunks_waiting()
    }

    /// Whether frames run no steps because the terrain's body has not yet been
    /// built whole; see [`build_terrain`](Self::build_terrain).
    pub fn holds_steps(&self) -> bool {
        self.ground == Ground::Building && self.terrain_waiting() > 0
    }
}
