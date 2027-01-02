//! The stores a tested game is started with: in memory, and empty at each start.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use placewright_roles::{GameId, InProcessMemoryHub, InProcessMessageHub, MemoryDataStore};
use placewright_script::Stores;

/// The game's own time in milliseconds, which the stores keep as its scripts do.
#[derive(Clone, Default)]
pub(super) struct GameClock(Arc<AtomicU64>);

impl GameClock {
    pub(super) fn set(&self, seconds: f64) {
        self.0.store((seconds * 1000.0) as u64, Ordering::Relaxed);
    }

    fn reader(&self) -> impl Fn() -> u64 + Send + 'static {
        let clock = Arc::clone(&self.0);
        move || clock.load(Ordering::Relaxed)
    }
}

pub(super) fn in_memory(clock: &GameClock) -> Stores {
    Stores {
        game: GameId(0),
        data: Box::new(MemoryDataStore::new()),
        messaging: Box::new(InProcessMessageHub::new().connect()),
        memory: Box::new(InProcessMemoryHub::new(Box::new(clock.reader())).connect()),
        unix_ms: Box::new(clock.reader()),
        outside: Default::default(),
    }
}
