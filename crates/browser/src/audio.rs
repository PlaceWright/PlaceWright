//! The browser client's sound output: the page's Web Audio.
//!
//! A browser lets a page make sound only after the player has pressed a key or a
//! button on it. So the audio context is made at the first key or button the page
//! hands over, and until then nothing is played: a sound that is not looped is
//! dropped rather than heard late, and a looped one starts when the context does.
//! Each voice is a buffer source through a gain node, which play the clip, loop it
//! and change its speed themselves.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use placewright_sound::{Clip, Output, Settings, VoiceId};
use web_sys::{
    AudioBuffer, AudioBufferSourceNode, AudioContext, AudioContextState, AudioScheduledSourceNode,
    GainNode,
};

/// One voice that plays.
struct Voice {
    source: AudioBufferSourceNode,
    gain: GainNode,
}

/// A looped voice asked for before the page could play anything.
struct Held {
    voice: VoiceId,
    content: String,
    clip: Arc<Clip>,
    settings: Settings,
    from: f64,
}

#[derive(Default)]
struct Audio {
    context: Option<AudioContext>,
    /// Set once a context could not be made: the page plays nothing.
    failed: bool,
    /// Each clip as the context holds it, by content.
    buffers: HashMap<String, AudioBuffer>,
    voices: HashMap<VoiceId, Voice>,
    held: Vec<Held>,
}

/// The page's audio. Its clones share one context: the client's sounds hold one,
/// and the page's input another, to start the context at the first key or button.
#[derive(Clone, Default)]
pub struct PageAudio(Rc<RefCell<Audio>>);

fn warn(text: &str) {
    web_sys::console::warn_1(&format!("placewright-browser: {text}").into());
}

impl Audio {
    /// The context, if it runs.
    fn running(&self) -> Option<&AudioContext> {
        let context = self.context.as_ref()?;
        (context.state() == AudioContextState::Running).then_some(context)
    }

    fn buffer(&mut self, content: &str, clip: &Clip) -> Result<AudioBuffer, String> {
        if let Some(buffer) = self.buffers.get(content) {
            return Ok(buffer.clone());
        }
        let context = self.context.as_ref().ok_or("there is no audio context")?;
        let channels = clip.channels.max(1);
        let frames = clip.frames().max(1) as u32;
        let buffer = context
            .create_buffer(u32::from(channels), frames, clip.rate as f32)
            .map_err(|error| format!("{error:?}"))?;
        let mut samples = vec![0.0_f32; frames as usize];
        for channel in 0..channels {
            for (frame, sample) in samples.iter_mut().enumerate() {
                *sample = clip.sample(frame, channel);
            }
            buffer
                .copy_to_channel(&samples, i32::from(channel))
                .map_err(|error| format!("{error:?}"))?;
        }
        self.buffers.insert(content.to_owned(), buffer.clone());
        Ok(buffer)
    }

    fn start(&mut self, held: Held) -> Result<(), String> {
        let buffer = self.buffer(&held.content, &held.clip)?;
        let context = self.running().ok_or("the audio context does not run")?;
        let fail = |error: wasm_bindgen::JsValue| format!("{error:?}");
        let source = context.create_buffer_source().map_err(fail)?;
        let gain = context.create_gain().map_err(fail)?;
        source.set_buffer(Some(&buffer));
        source.connect_with_audio_node(&gain).map_err(fail)?;
        gain.connect_with_audio_node(&context.destination())
            .map_err(fail)?;
        let voice = Voice { source, gain };
        apply(&voice, held.settings);
        let offset = held.from.clamp(0.0, held.clip.seconds());
        voice
            .source
            .start_with_when_and_grain_offset(0.0, offset)
            .map_err(fail)?;
        self.voices.insert(held.voice, voice);
        Ok(())
    }
}

fn apply(voice: &Voice, settings: Settings) {
    voice.source.set_loop(settings.looped);
    voice.source.playback_rate().set_value(settings.speed);
    voice.gain.gain().set_value(settings.volume);
}

impl PageAudio {
    /// Starts the page's audio, if it has not started: the page calls it from the
    /// handler of a key or a button, which is when a browser allows it. The looped
    /// voices asked for until then start.
    pub fn unlock(&self) {
        let mut audio = self.0.borrow_mut();
        if audio.failed {
            return;
        }
        if audio.context.is_none() {
            match AudioContext::new() {
                Ok(context) => audio.context = Some(context),
                Err(error) => {
                    audio.failed = true;
                    warn(&format!("no sound: {error:?}"));
                    return;
                }
            }
        }
        if let Some(context) = &audio.context {
            if context.state() != AudioContextState::Running {
                // It runs once the browser allows; until then this does nothing.
                let _ = context.resume();
            }
        }
        if audio.running().is_none() {
            return;
        }
        for held in std::mem::take(&mut audio.held) {
            if let Err(error) = audio.start(held) {
                warn(&format!("a sound does not play: {error}"));
            }
        }
    }

    /// Stops every voice: the client they were of is gone, and the next one numbers its
    /// own from the start again.
    pub fn silence(&self) {
        let mut audio = self.0.borrow_mut();
        audio.held.clear();
        for (_, voice) in audio.voices.drain() {
            end(&voice);
        }
    }
}

fn end(voice: &Voice) {
    let node: &AudioScheduledSourceNode = voice.source.as_ref();
    // One that has ended by itself is stopped already.
    let _ = node.stop();
    let _ = voice.gain.disconnect();
}

impl Output for PageAudio {
    fn play(
        &mut self,
        voice: VoiceId,
        content: &str,
        clip: Arc<Clip>,
        settings: Settings,
        from: f64,
    ) {
        let held = Held {
            voice,
            content: content.to_owned(),
            clip,
            settings,
            from,
        };
        let mut audio = self.0.borrow_mut();
        if audio.running().is_none() {
            if settings.looped && !audio.failed {
                audio.held.push(held);
            }
            return;
        }
        if let Err(error) = audio.start(held) {
            warn(&format!("the sound `{content}` does not play: {error}"));
        }
    }

    fn set(&mut self, voice: VoiceId, settings: Settings) {
        let mut audio = self.0.borrow_mut();
        if let Some(playing) = audio.voices.get(&voice) {
            apply(playing, settings);
        }
        for held in audio.held.iter_mut().filter(|held| held.voice == voice) {
            held.settings = settings;
        }
    }

    fn stop(&mut self, voice: VoiceId) {
        let mut audio = self.0.borrow_mut();
        audio.held.retain(|held| held.voice != voice);
        if let Some(playing) = audio.voices.remove(&voice) {
            end(&playing);
        }
    }
}
