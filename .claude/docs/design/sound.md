# Sound

Part of the [headless core design](../core-design.md): the `Sound` instance in scripts, the commands a runtime gives, how a client fetches and plays a clip, the native and browser outputs, and the default death sound.

**Proposed:** everything in this doc. It is built and tested, and waits on the owner.

## The tree decides

A `Sound` plays while its `Playing` is true and it is in the game, under the root and not destroyed, whoever set `Playing`: a script on this side, the place file, or the server through replication, so a sound a server plays is heard on every client, as on Roblox. The runtime listens to `DescendantAdded` on the root and takes every `Sound` already in the tree when it is made. Each step, and each time the host takes the commands, it compares every `Sound` with what it last told and gives the commands that bring the output in line:

| Command | Given when |
|---|---|
| `Load { content }` | A `Sound` first names a clip, so it is fetched before it plays |
| `Play { voice, content, settings, from }` | It starts playing: a new voice each time |
| `Set { voice, settings }` | `Volume`, `PlaybackSpeed` or `Looped` changed while it plays |
| `Stop { voice }` | `Playing` went false, the clip ended, `SoundId` changed, or it left the game |

`settings` are the volume, the speed and whether it loops. `Volume` is held between 0 and 10 and is the gain itself, so the default 0.5 plays a clip at half its amplitude. `SoundId` is read as `AnimationId` is: the documented ways of writing one asset id name one clip. The types are in `placewright-sound`; the runtime keeps no commands until its host calls `Runtime::hear_sounds()` at startup, so a game server keeps none.

## In scripts

| Member | Does |
|---|---|
| `Play()` | Sets `Playing`, from the start; played again while it plays, it starts over. Fires `Played` |
| `Stop()` | Clears `Playing` and goes back to the start. Fires `Stopped` |
| `Pause()`, `Resume()` | Clear and set `Playing`, keeping the place. Fire `Paused` and `Resumed` |
| `IsPlaying` | Whether a voice plays; written by the runtime |
| `TimeLength`, `IsLoaded` | Set once the host says the clip has loaded, when `Loaded` fires |
| `TimePosition` | Seconds into the clip, written each step |
| `Ended`, `DidLoop` | Fire with the `SoundId` at the clip's end |

`Play` and `Stop` are an `AnimationTrack`'s too: the method of that name looks at the class of the instance it is called on.

A sound's time is kept by the runtime, by the step, not by the output: once the host has said how long a clip is (`Runtime::sound_loaded`), each step adds the step's length times the speed. At the end a looped sound goes round and fires `DidLoop`; another stops, `Playing` and `IsPlaying` go false, `TimePosition` goes back to 0 and `Ended` fires. Until the length is known the time stands still, so a sound whose clip never comes never ends.

## The client's side

`placewright_client::Sounds` holds a loader over the game's pack and the host's output, and `Client::set_sounds` gives it to the client at startup. At the end of each frame `Client::play_sounds` takes the runtime's commands and carries them out: a `Load` asks the loader; a `Play` whose clip has come goes to the output at once, and one whose clip has not waits for it; a `Stop` drops one that waits. Each clip that comes is read, a stretch of it each frame so that a long one does not hold a frame up, handed to the waiting voices and told to the runtime with its length. One that cannot be had is warned of once.

```rust
pub trait Output {
    fn play(&mut self, voice: VoiceId, content: &str, clip: Arc<Clip>, settings: Settings, from: f64);
    fn set(&mut self, voice: VoiceId, settings: Settings);
    fn stop(&mut self, voice: VoiceId);
}
```

| Output | Where |
|---|---|
| `Recording`: keeps what it is told, for tests | `placewright-sound` |
| `Silent`: plays nothing | `placewright-sound` |
| `Mixer`: mixes every voice, resampled with a straight line between samples, into a buffer a device asks to have filled | `placewright-sound` |
| The default audio device, through `cpal`, with a `Mixer` on the device's thread told of voices over a channel | `crates/player/src/machine/audio.rs` |
| The page's Web Audio: a buffer source and a gain node for each voice | `crates/browser/src/audio.rs` |

**Native.** The player opens the default output device in its own format when a game starts. With no device, or one that will not open, it says so once on standard error and the game is silent. Under `--hidden` it opens no device at all. On Linux `cpal` speaks ALSA, so building the player there needs the ALSA headers (`libasound2-dev`); the server links none of it.

**Browser.** A browser lets a page make sound only after a key or a button has been pressed on it. The audio context is made at the first key or button the page hands the client; until it runs, a sound that is not looped is dropped rather than heard late, and a looped one starts when the context does.

## Clips in a pack

A `sound` asset is a WAV file (PCM samples of 8, 16, 24 or 32 bits, or 32-bit floats) or an Ogg Vorbis file, in any number of channels, at any rate, or an MP3 file of one or two channels. The packager makes a WAV of a FLAC file. `lewton` decodes the Ogg and `nanomp3` the MP3; both are Rust and build for the browser. FLAC is not read, nor is a file whose rate or channels change part way. An Ogg or an MP3 file is read a stretch at each turn, so a long one holds up no frame. The engine's own is `placewright://sounds/death`, from `assets/sounds/death.wav`: mono, 16-bit, 44.1 kHz, about a third of a second, made with a sound-effect model and trimmed. No sound is made in code. `placewright_sound::DEATH_WAV` compiles it in, and `placewright_assets::content::engine` adds it to the engine's pack.

**MP3.** An encoder pads a sound with silence at both ends. When the file's first frame is an Xing or Info frame that gives the padding, as LAME and FFmpeg write it, exactly that much is left out, so a loop has no gap; without it, all that decodes is played. ID3v2 tags before the sound, and ID3v1 and APE tags after it, are passed over. A damaged frame plays as silence. `nanomp3` 0.2.0 panics on a frame at 8 kHz whose short blocks are mixed with long ones, which only a damaged file is likely to hold, so `mp3.rs` clears the bit that says so before the decoder sees it.

## The death sound

A fourth default script, `DefaultSounds` from `assets/scripts/sounds.luau`, goes into `StarterPlayerScripts` as the [other defaults](client-scripts.md#the-default-scripts) do, unless the container holds a child named `RbxCharacterSounds` or `DefaultSounds`. For each of the local player's characters it puts a `Sound` named `Died`, naming `placewright://sounds/death`, in the root part, and plays it when the `Humanoid` fires `Died`. So each death of the client's own character is heard once, and the clip is fetched when the character arrives, before it is needed. Roblox's own character sounds script also gives other players' characters their sounds, heard from where they are; without positioned sound ours gives only the local player's. A character that fell off the world has lost its root part and that `Sound` with it, so the script then puts a new `Died` in the character model and plays that.
