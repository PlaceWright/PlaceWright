// The page's audio thread: an instance of the game's module with a memory of its own,
// whose sound engine (`crates/browser/src/worklet.rs`) makes every sample. The page sends
// clips and mixes; what the engine measures goes back.

// How many times it is asked for sound between two readings: about every 20 ms.
const MEASURED_EVERY = 8;

class Sound extends AudioWorkletProcessor {
  constructor({ processorOptions: { module, channels } }) {
    super();
    // The engine calls nothing outside itself, but a module is not made without its
    // imports.
    const imports = {};
    for (const { module: from, name, kind } of WebAssembly.Module.imports(module)) {
      // The one that is not a function is the tag of the exceptions script throws.
      (imports[from] ??= {})[name] = kind === "tag" ? WebAssembly.JSTag : () => 0;
    }
    this.engine = new WebAssembly.Instance(module, imports).exports;
    this.channels = channels;
    this.asked = 0;
    this.engine.sound_start(sampleRate, channels);
    this.port.onmessage = ({ data }) => this.told(data);
  }

  // Its memory moves as it grows, so a view is made for each use.
  told({ clip, mix }) {
    const { engine } = this;
    if (clip) {
      const at = engine.sound_samples_at(clip.samples.length) >>> 0;
      new Float32Array(engine.memory.buffer, at, clip.samples.length).set(clip.samples);
      engine.sound_clip(clip.number, clip.rate, clip.channels);
    }
    if (mix) {
      const at = engine.sound_numbers_at(mix.length) >>> 0;
      new Float64Array(engine.memory.buffer, at, mix.length).set(mix);
      engine.sound_mix();
    }
  }

  process(_inputs, [output]) {
    const { engine, channels } = this;
    const frames = output[0].length;
    const at = engine.sound_fill(frames) >>> 0;
    const made = new Float32Array(engine.memory.buffer, at, frames * channels);
    output.forEach((channel, c) => {
      if (c >= channels) return;
      for (let i = 0; i < frames; i++) channel[i] = made[i * channels + c];
    });
    if (this.asked++ % MEASURED_EVERY === 0) {
      const count = engine.sound_reading();
      const from = engine.sound_reading_at() >>> 0;
      const reading = new Float64Array(engine.memory.buffer, from, count).slice();
      this.port.postMessage(reading, [reading.buffer]);
    }
    return true;
  }
}

registerProcessor("placewright-sound", Sound);
