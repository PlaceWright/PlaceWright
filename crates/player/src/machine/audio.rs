//! The native player's sound output: the machine's default audio device, through
//! `cpal`. The device's own thread asks for samples; an [`Engine`] there makes them from
//! the clips and the mix this side gives it over a channel, and says what it measures.
//!
//! With no device, or one that will not open, the player plays on in silence.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use placewright_sound::{Clip, Engine, Mix, Output, Reading, Silent};

/// What the device's thread is told.
enum Event {
    Clip(String, Arc<Clip>),
    Mix(Mix),
}

/// The most channels a device is given sound for: seven speakers and one for the bass.
const MOST_CHANNELS: u16 = 8;
/// How often the device's thread says what it measures, in seconds.
const MEASURED_EVERY: f64 = 0.01;

/// The default audio device, playing.
pub struct Device {
    events: Sender<Event>,
    measured: Arc<Mutex<Reading>>,
    /// How many samples the device has asked for. Only a check reads it.
    #[cfg_attr(not(test), allow(dead_code))]
    asked: Arc<AtomicU64>,
    /// Held so that it plays; dropped, it stops.
    _stream: cpal::Stream,
}

impl Device {
    /// Opens the default output device in its own format.
    pub fn open() -> Result<Device, String> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or("there is no audio output device")?;
        let config = device
            .default_output_config()
            .map_err(|error| format!("the audio device gives no format: {error}"))?;
        let format = config.sample_format();
        let config: StreamConfig = config.into();
        let (events, receiver) = mpsc::channel();
        let asked = Arc::new(AtomicU64::new(0));
        let measured = Arc::new(Mutex::new(Reading::default()));
        let feed = Feed {
            events: receiver,
            asked: Arc::clone(&asked),
            measured: Arc::clone(&measured),
        };
        let stream = match format {
            SampleFormat::F32 => stream::<f32>(&device, config, feed),
            SampleFormat::F64 => stream::<f64>(&device, config, feed),
            SampleFormat::I16 => stream::<i16>(&device, config, feed),
            SampleFormat::I32 => stream::<i32>(&device, config, feed),
            SampleFormat::U16 => stream::<u16>(&device, config, feed),
            SampleFormat::U8 => stream::<u8>(&device, config, feed),
            other => Err(format!("its samples, {other}, are not played")),
        }?;
        stream
            .play()
            .map_err(|error| format!("the audio device does not start: {error}"))?;
        Ok(Device {
            events,
            measured,
            asked,
            _stream: stream,
        })
    }

    /// How many samples the device has asked for since it opened.
    #[cfg(test)]
    pub fn asked(&self) -> u64 {
        self.asked.load(Ordering::Relaxed)
    }

    fn send(&self, event: Event) {
        // A device whose thread has gone has nothing to tell.
        let _ = self.events.send(event);
    }
}

/// What the device's thread and this side share.
struct Feed {
    events: Receiver<Event>,
    asked: Arc<AtomicU64>,
    measured: Arc<Mutex<Reading>>,
}

/// A stream that mixes into samples of type `T`.
fn stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    feed: Feed,
) -> Result<cpal::Stream, String> {
    let channels = usize::from(config.channels.max(1));
    let filled = config.channels.clamp(1, MOST_CHANNELS);
    let mut engine = Engine::new(config.sample_rate, filled);
    let mut said = 0.0;
    let mut mix = Vec::new();
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                while let Ok(event) = feed.events.try_recv() {
                    match event {
                        Event::Clip(content, clip) => engine.clip(content, clip),
                        Event::Mix(mix) => engine.apply(&mix),
                    }
                }
                let filled = usize::from(filled);
                mix.resize(data.len() / channels * filled, 0.0);
                engine.fill(&mut mix);
                for (out, frame) in data.chunks_mut(channels).zip(mix.chunks(filled)) {
                    for (at, out) in out.iter_mut().enumerate() {
                        *out = T::from_sample(frame.get(at).copied().unwrap_or(0.0));
                    }
                }
                if engine.time() - said >= MEASURED_EVERY {
                    // While this side reads the last, that one is good enough.
                    if let Ok(mut measured) = feed.measured.try_lock() {
                        *measured = engine.reading();
                        said = engine.time();
                    }
                }
                feed.asked.fetch_add(data.len() as u64, Ordering::Relaxed);
            },
            |error| eprintln!("placewright-player: the audio device failed: {error}"),
            None,
        )
        .map_err(|error| format!("the audio device does not open: {error}"))
}

impl Output for Device {
    fn clip(&mut self, content: &str, clip: Arc<Clip>) {
        self.send(Event::Clip(content.to_owned(), clip));
    }

    fn mix(&mut self, mix: &Mix) {
        self.send(Event::Mix(mix.clone()));
    }

    fn reading(&mut self) -> Option<Reading> {
        let measured = self.measured.lock();
        Some(measured.unwrap_or_else(PoisonError::into_inner).clone())
    }
}

/// Where a game's sounds are heard: the default device, or nothing when the
/// window is hidden, as in an automated run, which opens no device at all. A
/// device that cannot be had is warned of, and the game is silent.
pub fn output(hidden: bool) -> Box<dyn Output> {
    if hidden {
        return Box::new(Silent);
    }
    match Device::open() {
        Ok(device) => Box::new(device),
        Err(error) => {
            eprintln!("placewright-player: no sound: {error}");
            Box::new(Silent)
        }
    }
}

#[cfg(test)]
mod tests {
    use placewright_sound::mix::{Kind, Link, Node, Voice};
    use placewright_sound::NodeId;

    use super::*;

    /// The default device opens, asks for samples, and takes a voice, played silently
    /// but measured. Ignored, as it needs an audio device: `cargo test -p
    /// placewright-player -- --ignored audio`.
    #[test]
    #[ignore = "opens the machine's audio device"]
    fn the_default_device_opens_and_asks_for_samples() {
        let mut device = Device::open().unwrap();
        let clip = Arc::new(placewright_sound::wav::read(placewright_sound::DEATH_WAV).unwrap());
        device.clip(placewright_sound::DEATH, clip);
        let (voice, output) = (NodeId(1), NodeId(2));
        let silent = Voice {
            volume: 0.0,
            looped: true,
            ..Voice::of(placewright_sound::DEATH)
        };
        let node = |id, kind| Node { id, kind };
        device.mix(&Mix {
            nodes: vec![node(voice, Kind::Voice(silent)), node(output, Kind::Output)],
            links: vec![Link::plain(voice, output)],
        });
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert!(device.asked() > 0);
        let reading = device.reading().unwrap();
        assert!(reading.time > 0.1);
        assert_eq!(reading.loudness.len(), 1);
        assert!(reading.loudness[0].1 > 0.0);
        device.mix(&Mix::default());
    }
}
