# Sound

Part of the [headless core design](../core-design.md): how a runtime makes a mix of what is to be heard, the engine that renders it, the native and browser outputs, what crosses between the sides, clips in a pack, and the characters' sounds. What scripts can use, member by member, is in the [feature list](../features/sound.md). `fixtures/places/12-sound` [demonstrates it](../sound-place.md).

**Proposed:** everything in this doc. It is built and tested, and waits on the owner. What is said to be as in Studio was seen there or is in the public documentation.

## From the tree to the ear

```text
tree --(script: playback/sound)--> Mix --(client: Sounds)--> Output --> Engine --> samples
                                    ^                                     |
                                    +------------- Reading <--------------+
```

The tree decides. Each frame the runtime reads what plays, where it is and through what it goes, and makes one `Mix`: a graph of nodes and links. The host is given it as `Command::Mix` when it differs from the last. A mix says how things are, not what to do, so an output that starts late, or a page whose player has pressed nothing yet, needs only the last one.

| Node | Is |
|---|---|
| `Voice` | A clip that plays: its volume, speed, loop and regions, and a cue that changes each time it goes on from another place |
| `Sum` | What comes in, at a volume: a `SoundGroup`, a fader, an emitter, a listener |
| `Effect` | One effect, or a bypassed one |
| `Splitter`, `Mixer` | Channels taken apart and put together |
| `Analyzer` | Measures and passes nothing on |
| `Output` | The device |

A link may take or fill one channel, be the side input of a compressor, or have a `Place`: a gain, a direction from the listener, how much of what is round the listener it fills, and the frequency it is dull above.

A `Sound` is a voice, then its effects, then its place, then its group with that one's effects, and so on up the groups, then the place's `AmbientReverb`. The audio instances are nodes joined as their wires join them, with a placed link from each emitter to each listener that hears it. A group with effects, the reverb of the place and the echo of a room stay in the mix while nothing plays, so that what ended dies away. A side input or a way through the air that would make sound go round is left out.

The runtime gives no commands until its host calls `Runtime::hear_sounds()`, so a game server keeps none. The other commands are `Load`, given when a clip is first named, and `Waveform`, for `GetWaveformAsync`.

`crates/script/src/playback/sound/` holds it, a file for each topic; `mod.rs` lists them.

## Time

The runtime keeps a sound's time, by the step and not by the output, so `Ended` fires on time on a side that hears nothing. Once the host has said how long a clip is (`Runtime::sound_loaded`), each step adds its length times the speed. Until then the time stands still and `Play` waits. A sound that does not play is looked at again only when the tree's `edits` of it, where anything is in the tree, or the lengths known have changed.

As seen in Studio:

- `Play` starts from the last `TimePosition` a script set, or from 0. While the sound plays, it starts over at 0. `Stop` and the end put `TimePosition` back to 0; `Pause` and `Resume` keep the place.
- `Playing` set from a script goes on or stops where it is and fires none of `Played`, `Resumed`, `Paused` and `Stopped`.
- With regions on, it starts at the start of `PlaybackRegion` and ends at its end, and a looped one goes round `LoopRegion` from the first pass.
- A `TimePosition` past the end ends it in the next step.
- A sound out of the game keeps its place and its time stands still. `IsLoaded` goes false as it leaves, and `Loaded` fires again when it comes back.
- An `AudioPlayer` differs: `Stop` keeps the place, and `Play(atTime)` has it wait for a time of `SoundService:GetMixerTime()`.
- `PlayOnRemove` and `PlayLocalSound` play a copy that has no instance. The sound itself does not say that it plays.

## Where it is heard from

A `Sound` in a part or an attachment is heard from there, and any other everywhere. `RolloffScale` times how far beyond `RollOffMinDistance` it is, is how far it counts as.

| Mode | How loud, between the two distances |
|---|---|
| `Inverse` | The least over the distance. Nothing from `RollOffMaxDistance` |
| `Linear` | An even line to nothing |
| `LinearSquare` | That squared |
| `InverseTapered` | The lesser of `Inverse` and `LinearSquare` |

An emitter with no curve is heard whole within 4 studs and by 4 over the distance beyond. The curves of emitters and listeners, by distance and by the angle from their `LookVector`, multiply it. A near sound fills more of what is round the listener: a half angle of 2·atan(1 / distance).

**The listener.** What `SetListener` was given, else the `ListenerType` properties, else the camera. The two do not write to each other, as in Studio. `DefaultListenerLocation` makes an `AudioListener`, an `AudioDeviceOutput` and a `Wire` on each client, at the camera or at the character, which turns as the camera does.

**Doppler.** For a `Sound` alone: the pitch is times (c - listener) / (c - source) with c 340 metres a second at `DistanceFactor` studs to one, `DopplerScale` times the speeds, and held between a quarter and 4. What goes faster than sound in one step was put there and moves no pitch.

**Volumetric.** With `VolumetricAudio` `Enabled`, a sound is heard from the nearest point of its part's box, and all round from within. `Automatic` is read as off.

**Walls.** With `AcousticSimulationEnabled`, rays find what is between a source and its listener, 12 pairs a frame, each good for 6 frames, and what is heard moves to what was found a quarter of the way each frame. A wall leaves 0.35 of a sound and dulls it above 700 Hz; a way round its edge, looked for 3, 8 and 16 studs to each side, lets more by and is where the sound seems to come from. 14 rays from the listener measure the room, whose size and closeness make an echo. A part with `AudioCanCollide` off is in nobody's way, nor is one that the source, the listener or the player's own character is in.

## The engine

`placewright_sound::Engine` renders a mix: `apply(&Mix)`, `clip(content, Arc<Clip>)`, `fill(&mut [f32])`, `reading()`. It is Rust with no device, clock or thread, and every output renders with one, so a game sounds the same through each. It works in stretches of a fixed number of frames, each node after those it hears; a change of volume is spread over a stretch, and the step that something cut short leaves is smoothed over 3 milliseconds.

Streams are of 1 to 12 channels, mono to 7.1.4. Going to fewer speakers keeps the power. A placed sound is spread over the two nearest speakers of the output's layout. The engine's own effects are in `engine/effects.rs`, with delays, filters, a reverb of eight delay lines and a pitch shifter in files of their own; none is another library's.

| Older effect | Rendered as |
|---|---|
| Each `SoundEffect` | The effect of the same kind of the audio instances, with its own ranges. Lowest `Priority` first; of one priority, in a fixed order: compressor, distortion, equalizer, pitch shift, flange, chorus, tremolo, echo, reverb |
| `AmbientReverb` | The reverb, with the numbers FMOD's public reference gives for its presets of the same names |

A `Reading` goes back: the seconds rendered, how loud each voice is, and each analyzer's peak, mean and spectrum. The runtime gives it to `PlaybackLoudness`, `AudioAnalyzer` and `GetMixerTime`. `PlaybackLoudness` is 1000 times the root mean square of the clip where it plays, whatever its volume and distance, as in Studio.

## The outputs

`placewright_client::Sounds` holds a loader over the game's pack and the host's output, and `Client::set_sounds` gives it to the client at startup. At the end of each frame it takes the runtime's commands: it fetches clips and has them read on the host's other threads, or with no runner (`Sounds::set_runner`), as in a browser, reads them itself, a stretch of one after another for 4 ms of a frame (`SOUNDS_A_FRAME`), tells the runtime how long each is, hands clips and mixes to the output, and gives what the output measures back. A clip that cannot be had is warned of once.

```rust
pub trait Output {
    fn clip(&mut self, content: &str, clip: Arc<Clip>);
    fn mix(&mut self, mix: &Mix);
    fn reading(&mut self) -> Option<Reading>;
}
```

| Output | Where |
|---|---|
| `Recording`: keeps what it is told, for tests | `placewright-sound` |
| `Silent`: plays nothing | `placewright-sound` |
| The default audio device, through `cpal`, with the engine on the device's thread | `crates/player/src/machine/audio.rs` |
| The page's Web Audio, with the engine on the page's audio thread | `crates/browser/src/audio.rs`, `worklet.rs`, `page/sound.js` |

**Native.** The player opens the default output device in its own format when a game starts, with up to 8 channels. With no device, or one that will not open, it says so once on standard error and the game is silent. Under `--hidden` it opens no device at all. On Linux `cpal` speaks ALSA, so building the player there needs the ALSA headers (`libasound2-dev`); the server links none of it.

**Browser.** An `AudioWorklet` makes a second instance of the client's own WebAssembly module on the audio thread, with a memory of its own, and calls the plain functions of `worklet.rs`. The page posts it clips and mixes as arrays of numbers (`sound/src/wire.rs`), and it posts a reading back about every 20 milliseconds. It fills six channels where the device has them, and two elsewhere. A browser lets a page make sound only after a key or a button has been pressed on it, so the audio context is made at the first one the page hands the client. What played by then is heard from where it has got to, and what ended is not heard. `placewright.soundTime` and `placewright.sounds` tell whoever watches the page what is heard.

## Between the sides

The server keeps what was last done to a sound in a hidden property, `PlaybackCue`: a count, what was done, by whom, where in the clip and at what server time. It crosses as any property does.

- A client told of a new cue does the same to its own copy and fires the same event, as in Studio. From then on each side keeps its own time and fires its own `Ended` and `DidLoop`.
- A client just given a sound that began over 2 seconds before goes on from where it has got to; one that ended by then is not heard. An `AudioPlayer` always makes up for the time the word took.
- What a client's script does stays there. With `RespectFilteringEnabled` off, its `Play`, `Stop`, `Pause` and `Resume` go to the server, which does the same for everyone else.
- `TimePosition`, `Playing` and what is measured do not cross by themselves.

A server hears nothing but its scripts are told of ends, so its pack has a list of how long each sound is (`placewright://sounds/lengths`), read by `placewright_simulation::SoundLengths`, with [each video](video.md#a-videoplayer) in it by the name `video <width> <height> <content id>`. A sound in no pack never loads and never ends.

## Clips in a pack

A `sound` asset is a WAV file (PCM samples of 8, 16, 24 or 32 bits, or 32-bit floats) or an Ogg Vorbis file, in any number of channels, at any rate, or an MP3 file of one or two channels. The packager makes a WAV of a FLAC file ([assets](../features/assets.md)), and the client refuses one. It writes a sound again as Ogg Vorbis where [the project's compression](../packager.md#images-meshes-and-sounds) says. A file whose rate or channels change part way is not read. Where there is no other thread, an Ogg or an MP3 file is read a stretch at a time, so a long one holds up no frame, and room for all of it is made at the start. An Ogg file is as long as its last page says: what its last packets hold past that is cut off, or a loop of it would have a gap.

| Dependency | For | Licence |
|---|---|---|
| `lewton` | Ogg Vorbis | MIT or Apache-2.0 |
| `nanomp3` | MP3 | MIT or Apache-2.0 |
| `cpal` | The native device; the player alone | Apache-2.0 |
| `claxon` | FLAC; the packager alone | Apache-2.0 |

Both decoders of the client are Rust and build for the browser.

**MP3.** An encoder pads a sound with silence at both ends. When the file's first frame is an Xing or Info frame that gives the padding, as LAME and FFmpeg write it, exactly that much is left out, so a loop has no gap; without it, all that decodes is played. ID3v2 tags before the sound, and ID3v1 and APE tags after it, are passed over. A damaged frame plays as silence. `nanomp3` 0.2.0 panics on a frame at 8 kHz whose short blocks are mixed with long ones, which only a damaged file is likely to hold, so `mp3.rs` clears the bit that says so before the decoder sees it.

## The characters' sounds

The default script `DefaultSounds`, from `assets/scripts/sounds.luau`, goes into `StarterPlayerScripts` as the [other defaults](client-scripts.md#the-default-scripts) do, unless the container holds a child named `RbxCharacterSounds` or `DefaultSounds`. On each client it gives every player's character its sounds, in the root part, heard from there: `Volume` 0.65, fading from 5 studs to nothing at 150. Their names, numbers and when they play are as seen in Studio; the script and the clips are our own. The clips are listed in the [asset brief](../asset-brief.md#character-sounds).

| Sound | Plays |
|---|---|
| `Running` | While it runs or walks, at 1.85 times the speed |
| `Climbing` | While it climbs and moves |
| `Swimming` | While it swims, at 1.6 times the speed |
| `Jumping`, `GettingUp`, `Died` | Once, as it does |
| `FreeFalling` | While it falls faster than about 75 studs a second, louder as it goes on |
| `Landing` | Once, as it lands from a fast fall, louder the faster |
| `Splash` | Once, as it falls into water, louder the faster |

With `SoundService.CharacterSoundsUseNewApi` enabled each is an `AudioPlayer` wired to one `AudioEmitter` in the root part. A character that fell off the world has lost its root part and its sounds with it, so the script then plays a new `Died` in the character model.

`placewright_sound::CHARACTER_SOUNDS` compiles the clips in, and `placewright_assets::content::engine` adds them to the engine's pack.

## Not built

| What | Why |
|---|---|
| `AudioDeviceInput`: a player's microphone, and voice chat | It is the platform's: who may speak is its decision. The instance has its pins, wires and access list, and is silent |
| `AudioTextToSpeech`, `AudioSpeechToText` | The platform's services make and read the speech. `LoadAsync` gives `Failure`, and nothing is ever heard or read |
| `AssetService:SearchAudioAsync`, `AudioSearchParams`, `AudioPages` | They search the platform's own store |
| `AudioRecorder` | Its reference page says that it is not available yet |
| `AudioStreamReader`, `AudioStreamWriter`, `AudioWindSynthesizer`, `CustomSoundEffect`, `AssetSoundEffect`, `ChannelSelectorSoundEffect` | Not documented as usable in a game, or not to be made by scripts. In a place, sound goes through the effects unchanged |
