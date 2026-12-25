# The sound place

`fixtures/places/12-sound/Sound.rbxlx` is the Baseplate, wider, with 20 stations that each demonstrate a part of [sound](features/sound.md). `placewright.toml` beside it makes the folder a project, and `assets/` holds its seven clips, all our own. No asset with one of their ids exists, so in Studio the place is silent.

Q and E, or the arrows on the screen, go from station to station. A station plays while the character is within 34 studs of its speaker, and the screen says what is to be heard. One that shows several things goes to the next every 4 seconds.

| Station | Demonstrates |
|---|---|
| 01 to 04 `RollOff…` | Each `RollOffMode`, from 5 to 40 studs |
| 05 `Everywhere` | A `Sound` in no part |
| 06 `Doppler` | A part that goes by at 90 studs a second |
| 07 `SoundGroups` | A `SoundGroup` in another, each turned down |
| 08 `SoundEffects` | Each `SoundEffect` |
| 09 `Regions` | `PlaybackRegion` and `LoopRegion` |
| 10 `Speed` | `PlaybackSpeed` |
| 11 `PlayOnRemove` | A copy destroyed again and again |
| 12 `AmbientReverb` | Some of the reverbs of `SoundService` |
| 13 `AudioEmitter` | An `AudioPlayer` wired to an `AudioEmitter` |
| 14 `AudioCurves` | The curves of an emitter that turns |
| 15 `AudioEffects` | Each effect of the audio instances, wired in by turns |
| 16 `AudioChannels` | Left and right changed over by a splitter and a mixer |
| 17 `AudioAnalyzer` | The spectrum as bars |
| 18 `AudioSidechain` | A compressor that goes by another player |
| 19 `AudioWalls` | A wall that comes and goes, with `AcousticSimulationEnabled` |
| 20 `Volumetric` | A long part, with `VolumetricAudio` enabled |

The clips, `9001200000000NN.wav`: 01 drums, 02 a tune, 03 a motor, 04 a ping, 05 four rising notes, 06 a low note at the left and a high one at the right, 07 a hiss. All but the ping and the notes loop with no gap.

`crates/player/src/tests/sound_place.rs` joins the place, goes to each station and renders what it plays, to check that it is heard.
