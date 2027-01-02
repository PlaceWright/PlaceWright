# Sound

The detail of the Sound row of the [feature list](index.md). How it is built, and what was seen in Studio, is in [the sound design](../design/sound.md). [The sound place](../sound-place.md) demonstrates it.

Each line is Built, Partial or Not built, as in the feature list. The lists hold every property, method and event that the public class pages give. It is the same on the native player and in the browser.

## Classes

| Class | Status |
|---|---|
| `Sound`, `SoundGroup`, `SoundService` | Built |
| `ChorusSoundEffect`, `CompressorSoundEffect`, `DistortionSoundEffect`, `EchoSoundEffect`, `EqualizerSoundEffect`, `FlangeSoundEffect`, `PitchShiftSoundEffect`, `ReverbSoundEffect`, `TremoloSoundEffect` | Built |
| `AudioPlayer`, `AudioEmitter`, `AudioListener`, `AudioDeviceOutput`, `Wire` | Built |
| `AudioChorus`, `AudioCompressor`, `AudioDistortion`, `AudioEcho`, `AudioEqualizer`, `AudioFader`, `AudioFilter`, `AudioFlanger`, `AudioGate`, `AudioLimiter`, `AudioPitchShifter`, `AudioReverb`, `AudioTremolo` | Built |
| `AudioAnalyzer`, `AudioChannelMixer`, `AudioChannelSplitter` | Built |
| `AudioDeviceInput` | Not built: the microphone is the platform's. Its members answer, and it is silent |
| `AudioTextToSpeech`, `AudioSpeechToText` | Not built: the speech is the platform's. `LoadAsync` gives `Failure` |
| `AudioSearchParams`, `AudioPages` | Not built: they search the platform's store |
| `AudioRecorder` | Not built: Roblox's page says it is not available yet |
| `AudioStreamReader`, `AudioStreamWriter`, `AudioWindSynthesizer`, `CustomSoundEffect`, `AssetSoundEffect`, `ChannelSelectorSoundEffect` | Not built: not for use in a game, or not documented |

## `Sound`

| Member | Status | Note |
|---|---|---|
| `SoundId`, `AudioContent` | Built | An asset of the game's pack: WAV, Ogg Vorbis, MP3 or FLAC |
| `Volume`, `PlaybackSpeed`, `Looped` | Built | Held to 0 to 10, and 0 to 20 |
| `Pitch` | Built | Deprecated. The same as `PlaybackSpeed` |
| `Playing`, `IsPlaying`, `isPlaying`, `IsPaused` | Built | `Playing` may be set |
| `TimePosition` | Built | May be set, to seek |
| `TimeLength`, `IsLoaded` | Built | |
| `PlaybackLoudness` | Built | 0 where nothing is heard, as on a server |
| `PlaybackRegionsEnabled`, `PlaybackRegion`, `LoopRegion` | Built | |
| `PlayOnRemove` | Built | |
| `RollOffMode`, `RollOffMinDistance`, `RollOffMaxDistance` | Built | All four modes |
| `MinDistance`, `MaxDistance`, `EmitterSize` | Built | Deprecated names |
| `SoundGroup` | Built | |
| `AcousticSimulationEnabled` | Built | |
| `Play`, `Stop`, `Pause`, `Resume` | Built | And `play`, `stop`, `pause` |
| `Played`, `Stopped`, `Paused`, `Resumed`, `Ended`, `DidLoop`, `Loaded` | Built | |

## `SoundGroup` and effects

| Member | Status | Note |
|---|---|---|
| `SoundGroup.Volume` | Built | Groups in groups, to 32 deep |
| `SoundEffect.Enabled`, `Priority` | Built | In a `Sound` or a `SoundGroup` |
| Every property of each effect | Built | `CompressorSoundEffect.SideChain` among them, by a `Sound` or a `SoundGroup` |

## `SoundService`

| Member | Status | Note |
|---|---|---|
| `AmbientReverb` | Built | All 24 |
| `DistanceFactor`, `DopplerScale`, `RolloffScale` | Built | |
| `SetListener`, `GetListener` | Built | A camera, a `CFrame`, a part's place, or its place and turn |
| `ListenerType`, `ListenerCFrame`, `ListenerObject` | Built | Until `SetListener` is called |
| `DefaultListenerLocation` | Built | |
| `PlayLocalSound` | Built | |
| `GetMixerTime` | Built | |
| `RespectFilteringEnabled` | Built | See [replication](replication.md) |
| `CharacterSoundsUseNewApi` | Built | |
| `VolumetricAudio` | Built | A script cannot set it, as in Studio |
| `AcousticSimulationEnabled`, `OcclusionEnabled`, `DiffractionEnabled`, `ReverbEnabled` | Built | How walls sound is our own |
| `OpenAttenuationCurveEditor`, `OpenDirectionalCurveEditor` | Not built | For Studio's plugins |

## The audio instances

Each has `GetConnectedWires`, `GetInputPins`, `GetOutputPins` and `WiringChanged`: built.

| Member | Status | Note |
|---|---|---|
| `Wire`: `SourceInstance`, `SourceName`, `TargetInstance`, `TargetName`, `Connected` | Built | One that would make a ring is not connected. A [`VideoPlayer`](gui.md#videoplayer-and-videodisplay) is a source too |
| `AudioPlayer`: `Asset`, `AssetId`, `AudioContent`, `AutoLoad`, `AutoPlay`, `IsPlaying`, `IsReady`, `Looping`, `LoopRegion`, `PlaybackRegion`, `PlaybackSpeed`, `TimeLength`, `TimePosition`, `Volume` | Built | |
| `AudioPlayer`: `Play`, `Stop`, `Cancel`, `GetWaveformAsync`, `Ended`, `Looped` | Built | `Play` and `Stop` at a time of the mixer's too |
| `AudioEmitter`, `AudioListener`: `SetDistanceAttenuation`, `GetDistanceAttenuation`, `SetAngleAttenuation`, `GetAngleAttenuation`, `AudioInteractionGroup`, `GetAudibilityFor`, `GetInteractingListeners`, `GetInteractingEmitters`, `PositionType`, `PositionInstance` | Built | |
| `AudioEmitter`: `DistanceAttenuationMode`, `DistanceAttenuationBounds` | Built | |
| `AudioEmitter`, `AudioListener`: `GetWorldCFrame` | Not built | |
| `AcousticSimulationEnabled` and the switch of each part of it | Built | |
| `SimulationFidelity` | Built | Deprecated. `None` turns it off |
| `AudioDeviceOutput.Player` | Built | Heard on that player's client alone |
| `AudioAnalyzer`: `PeakLevel`, `RmsLevel`, `SpectrumEnabled`, `WindowSize`, `GetSpectrum` | Built | |
| `AudioChannelSplitter`, `AudioChannelMixer`: `Layout`, and a pin for each channel | Built | Mono to 7.1.4 |
| Every property of each effect, `Bypass`, and `AudioFilter:GetGainAt` | Built | |
| `AudioCompressor`'s `Sidechain` pin | Built | |
| `BasePart.AudioCanCollide` | Built | |

## Characters

| What | Status | Note |
|---|---|---|
| The sounds of running, climbing, swimming, jumping, falling, landing, a splash, getting up and dying | Built | On every client, for every player's character, by our own clips |
| `RbxCharacterSounds` in `StarterPlayerScripts` | Built | It takes the place of ours |
| Voice chat | Not built | The platform's |
