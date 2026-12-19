//! The native player's sound output: the machine's default audio device, through
//! `cpal`. The device's own thread asks for samples; [`Mixer`] makes them from the
//! voices this side tells it of over a channel.
//!
//! With no device, or one that will not open, the player plays on in silence.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use placewright_sound::{Clip, Mixer, Output, Settings, Silent, VoiceId};

/// What the device's thread is told.
enum Event {
    Play(VoiceId, Arc<Clip>, Settings, f64),
    Set(VoiceId, Settings),
    Stop(VoiceId),
}

/// The default audio device, playing.
pub struct Device {
    events: Sender<Event>,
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
        let feed = (receiver, Arc::clone(&asked));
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

/// A stream that mixes into samples of type `T`.
fn stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    (events, asked): (Receiver<Event>, Arc<AtomicU64>),
) -> Result<cpal::Stream, String> {
    let mut mixer = Mixer::new(config.sample_rate, config.channels);
    let mut mix = Vec::new();
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                while let Ok(event) = events.try_recv() {
                    match event {
                        Event::Play(voice, clip, settings, from) => {
                            mixer.play(voice, "", clip, settings, from)
                        }
                        Event::Set(voice, settings) => mixer.set(voice, settings),
                        Event::Stop(voice) => mixer.stop(voice),
                    }
                }
                mix.resize(data.len(), 0.0);
                mixer.fill(&mut mix);
                for (out, sample) in data.iter_mut().zip(&mix) {
                    *out = T::from_sample(*sample);
                }
                asked.fetch_add(data.len() as u64, Ordering::Relaxed);
            },
            |error| eprintln!("placewright-player: the audio device failed: {error}"),
            None,
        )
        .map_err(|error| format!("the audio device does not open: {error}"))
}

impl Output for Device {
    fn play(&mut self, voice: VoiceId, _: &str, clip: Arc<Clip>, settings: Settings, from: f64) {
        self.send(Event::Play(voice, clip, settings, from));
    }

    fn set(&mut self, voice: VoiceId, settings: Settings) {
        self.send(Event::Set(voice, settings));
    }

    fn stop(&mut self, voice: VoiceId) {
        self.send(Event::Stop(voice));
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
    use super::*;

    /// The default device opens, asks for samples, and takes a voice, played
    /// silently. Ignored, as it needs an audio device: `cargo test -p
    /// placewright-player -- --ignored audio`.
    #[test]
    #[ignore = "opens the machine's audio device"]
    fn the_default_device_opens_and_asks_for_samples() {
        let mut device = Device::open().unwrap();
        let silent = Settings {
            volume: 0.0,
            ..Settings::default()
        };
        let clip = Arc::new(placewright_sound::wav::read(placewright_sound::DEATH_WAV).unwrap());
        device.play(VoiceId(1), placewright_sound::DEATH, clip, silent, 0.0);
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert!(device.asked() > 0);
        device.stop(VoiceId(1));
    }
}
