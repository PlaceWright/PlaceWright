//! The sound engine where the page's audio thread runs it: `page/sound.js` makes a second
//! instance of this module there, with a memory of its own, and calls what is here. They
//! are plain numbers in and out, as nothing else can be called without the page's glue.
//!
//! Each `sound_…_at` gives the place in memory of a list of that length, for the caller
//! to write to, and the call after it reads what was written.

use std::cell::RefCell;
use std::sync::Arc;

use placewright_sound::{read_mix, write_reading, Clip, Engine};
use wasm_bindgen::prelude::*;

#[derive(Default)]
struct Side {
    engine: Option<Engine>,
    channels: usize,
    numbers: Vec<f64>,
    samples: Vec<f32>,
    out: Vec<f32>,
}

thread_local! {
    static SIDE: RefCell<Side> = RefCell::default();
}

fn with<T>(run: impl FnOnce(&mut Side) -> T) -> T {
    SIDE.with_borrow_mut(run)
}

#[wasm_bindgen]
pub fn sound_start(rate: u32, channels: u16) {
    with(|side| {
        side.engine = Some(Engine::new(rate, channels));
        side.channels = usize::from(channels.max(1));
    });
}

#[wasm_bindgen]
pub fn sound_samples_at(count: usize) -> *mut f32 {
    with(|side| {
        side.samples = vec![0.0; count];
        side.samples.as_mut_ptr()
    })
}

/// Takes the samples written as the clip of a number.
#[wasm_bindgen]
pub fn sound_clip(number: u32, rate: u32, channels: u16) {
    with(|side| {
        let clip = Clip {
            rate,
            channels,
            samples: std::mem::take(&mut side.samples),
        };
        if let Some(engine) = &mut side.engine {
            engine.clip(number.to_string(), Arc::new(clip));
        }
    });
}

#[wasm_bindgen]
pub fn sound_numbers_at(count: usize) -> *mut f64 {
    with(|side| {
        side.numbers.clear();
        side.numbers.resize(count, 0.0);
        side.numbers.as_mut_ptr()
    })
}

/// Plays the mix written, its clips by their numbers.
#[wasm_bindgen]
pub fn sound_mix() {
    with(|side| {
        let mix = read_mix(&side.numbers);
        if let Some(engine) = &mut side.engine {
            engine.apply(&mix);
        }
    });
}

/// The next frames, their channels interleaved.
#[wasm_bindgen]
pub fn sound_fill(frames: usize) -> *const f32 {
    with(|side| {
        side.out.resize(frames * side.channels, 0.0);
        if let Some(engine) = &mut side.engine {
            engine.fill(&mut side.out);
        }
        side.out.as_ptr()
    })
}

/// Has what is measured written, and says how many numbers it is of.
/// [`sound_reading_at`] is where.
#[wasm_bindgen]
pub fn sound_reading() -> usize {
    with(|side| {
        let reading = side.engine.as_ref().map(Engine::reading);
        side.numbers = write_reading(&reading.unwrap_or_default());
        side.numbers.len()
    })
}

#[wasm_bindgen]
pub fn sound_reading_at() -> *const f64 {
    with(|side| side.numbers.as_ptr())
}
