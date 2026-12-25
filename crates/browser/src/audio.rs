//! The browser client's sound output: the page's Web Audio.
//!
//! The same engine makes the samples as in the native player, on the page's audio thread:
//! an audio worklet, `page/sound.js`, runs a second instance of this module there
//! ([`worklet`](crate::worklet)). This side sends it each clip and mix, and it sends back
//! what it measures.
//!
//! A browser lets a page make sound only after the player has pressed a key or a button on
//! it. So the audio context is made at the first key or button the page hands over. What
//! played by then is heard from where it has got to, and what ended is not heard.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use js_sys::{Array, Float32Array, Float64Array, Object, Reflect};
use placewright_sound::{read_reading, write_mix, Clip, Late, Mix, Output, Reading};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    AudioContext, AudioContextState, AudioWorkletNode, AudioWorkletNodeOptions, MessageEvent,
    MessagePort,
};

/// Where the page has the worklet's script, and the name it gives its processor.
const SCRIPT: &str = "./sound.js";
const PROCESSOR: &str = "placewright-sound";

/// The engine at work on the audio thread.
struct Running {
    node: AudioWorkletNode,
    port: MessagePort,
    /// Held for as long as readings and faults come.
    _heard: Closure<dyn FnMut(MessageEvent)>,
    _failed: Closure<dyn FnMut()>,
}

#[derive(Default)]
struct Audio {
    context: Option<AudioContext>,
    /// Set while the engine is being started, and once it could not be.
    starting: bool,
    failed: bool,
    running: Option<Running>,
    /// Each clip, by content, with the number the engine knows it by.
    clips: HashMap<String, (u32, Arc<Clip>)>,
    /// The mix that is to be heard, and how far each voice of it is while it is not.
    mix: Mix,
    late: Late,
    reading: Option<Reading>,
}

/// The page's audio. Its clones share one context: the client's sounds hold one,
/// and the page's input another, to start the context at the first key or button.
#[derive(Clone, Default)]
pub struct PageAudio(Rc<RefCell<Audio>>);

fn warn(text: &str) {
    web_sys::console::warn_1(&format!("placewright-browser: {text}").into());
}

/// The page's clock, in seconds.
fn now() -> f64 {
    let performance = web_sys::window().and_then(|window| window.performance());
    performance.map_or(0.0, |performance| performance.now() / 1000.0)
}

fn object(fields: &[(&str, JsValue)]) -> Result<Object, JsValue> {
    let object = Object::new();
    for (name, value) in fields {
        Reflect::set(&object, &(*name).into(), value)?;
    }
    Ok(object)
}

impl Running {
    /// Sends the audio thread one thing, whose memory goes with it.
    fn send(&self, name: &str, what: JsValue, memory: &JsValue) {
        let sent = object(&[(name, what)]).and_then(|message| {
            let moved = Array::of1(memory);
            self.port
                .post_message_with_transferable(&message, &moved.into())
        });
        if let Err(error) = sent {
            warn(&format!(
                "a sound does not reach the page's audio: {error:?}"
            ));
        }
    }

    fn clip(&self, number: u32, clip: &Clip) {
        let samples = Float32Array::from(clip.samples.as_slice());
        let memory = samples.buffer();
        let told = object(&[
            ("number", number.into()),
            ("rate", clip.rate.into()),
            ("channels", clip.channels.max(1).into()),
            ("samples", samples.into()),
        ]);
        if let Ok(told) = told {
            self.send("clip", told.into(), &memory);
        }
    }

    fn mix(&self, mix: &Mix, clips: &HashMap<String, (u32, Arc<Clip>)>) {
        // 0 is no clip's, so a voice whose clip has not come waits.
        let mut number = |content: &str| clips.get(content).map_or(0, |(number, _)| *number);
        let numbers = Float64Array::from(write_mix(mix, &mut number).as_slice());
        let memory = numbers.buffer();
        self.send("mix", numbers.into(), &memory);
    }
}

/// How many channels the engine is to fill: those of a surround system of five speakers
/// and a bass where the device has them, and two elsewhere.
fn channels(context: &AudioContext) -> u32 {
    let device = context.destination();
    let count = if device.max_channel_count() >= 6 {
        6
    } else {
        2
    };
    device.set_channel_count(count);
    count
}

impl PageAudio {
    /// Starts the page's audio, if it has not started: the page calls it from the
    /// handler of a key or a button, which is when a browser allows it.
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
        let Some(context) = audio.context.clone() else {
            return;
        };
        if audio.starting || audio.running.is_some() {
            if context.state() != AudioContextState::Running {
                // The browser stopped it, or did not take the first press for one.
                let _ = context.resume();
            }
            return;
        }
        audio.starting = true;
        drop(audio);
        // Asked for within the handler, as the browser wants.
        let resumed = context.resume();
        let this = self.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let started = this.start(&context, resumed).await;
            let mut audio = this.0.borrow_mut();
            audio.starting = false;
            if let Err(error) = started {
                audio.failed = true;
                warn(&format!("no sound: {error:?}"));
            }
        });
    }

    /// Starts the engine on the audio thread, and tells it all it is to know.
    async fn start(
        &self,
        context: &AudioContext,
        resumed: Result<js_sys::Promise, JsValue>,
    ) -> Result<(), JsValue> {
        JsFuture::from(resumed?).await?;
        JsFuture::from(context.audio_worklet()?.add_module(SCRIPT)?).await?;
        let channels = channels(context);
        let options = AudioWorkletNodeOptions::new();
        options.set_number_of_inputs(0);
        options.set_number_of_outputs(1);
        options.set_output_channel_count(&Array::of1(&channels.into()));
        let own = object(&[
            ("module", wasm_bindgen::module()),
            ("channels", channels.into()),
        ])?;
        options.set_processor_options(Some(&own));
        let node = AudioWorkletNode::new_with_options(context, PROCESSOR, &options)?;
        let shared = Rc::downgrade(&self.0);
        let heard = Closure::<dyn FnMut(MessageEvent)>::new(move |message: MessageEvent| {
            let numbers: Float64Array = message.data().unchecked_into();
            if let Some(audio) = shared.upgrade() {
                audio.borrow_mut().reading = Some(read_reading(&numbers.to_vec()));
            }
        });
        let shared = Rc::downgrade(&self.0);
        let failed = Closure::<dyn FnMut()>::new(move || {
            warn("no sound: the page's audio thread failed");
            if let Some(audio) = shared.upgrade() {
                let mut audio = audio.borrow_mut();
                audio.failed = true;
                audio.reading = None;
            }
        });
        node.set_onprocessorerror(Some(failed.as_ref().unchecked_ref()));
        let port = node.port()?;
        port.set_onmessage(Some(heard.as_ref().unchecked_ref()));
        node.connect_with_audio_node(&context.destination())?;
        let running = Running {
            node,
            port,
            _heard: heard,
            _failed: failed,
        };
        let mut audio = self.0.borrow_mut();
        for (number, clip) in audio.clips.values() {
            running.clip(*number, clip);
        }
        running.mix(&audio.late.catch_up(&audio.mix, now()), &audio.clips);
        audio.running = Some(running);
        Ok(())
    }

    /// Stops every voice: the client they were of is gone, and the next one numbers its
    /// own from the start again.
    pub fn silence(&self) {
        let mut this = self.clone();
        this.mix(&Mix::default());
        let mut audio = this.0.borrow_mut();
        audio.late = Late::default();
    }

    /// How many seconds of sound the page has played, and how many voices of it are
    /// heard. For whoever watches the page.
    pub fn heard(&self) -> (f64, usize) {
        let audio = self.0.borrow();
        let Some(reading) = &audio.reading else {
            return (0.0, 0);
        };
        let loud = reading.loudness.iter().filter(|(_, loud)| *loud > 0.0);
        (reading.time, loud.count())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.port.set_onmessage(None);
        self.node.set_onprocessorerror(None);
        let _ = self.node.disconnect();
    }
}

impl Output for PageAudio {
    fn clip(&mut self, content: &str, clip: Arc<Clip>) {
        let mut audio = self.0.borrow_mut();
        let next = audio.clips.len() as u32 + 1;
        // One of the same name takes its place.
        let number = audio.clips.get(content).map_or(next, |(number, _)| *number);
        if let Some(running) = &audio.running {
            running.clip(number, &clip);
        }
        audio.clips.insert(content.to_owned(), (number, clip));
        // A voice that waited for it was given no clip's number.
        if let Some(running) = &audio.running {
            running.mix(&audio.mix, &audio.clips);
        }
    }

    fn mix(&mut self, mix: &Mix) {
        let mut audio = self.0.borrow_mut();
        audio.mix = mix.clone();
        match &audio.running {
            Some(running) => running.mix(mix, &audio.clips),
            None => audio.late.note(mix, now()),
        }
    }

    fn reading(&mut self) -> Option<Reading> {
        self.0.borrow().reading.clone()
    }
}
