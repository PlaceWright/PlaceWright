# Video

Part of the [headless core design](../core-design.md): what a `VideoFrame` and a `VideoPlayer` play, from the game's pack to the screen and the ear.

| Where | Does |
|---|---|
| `crates/video` | Reads a WebM file, decodes its pictures and its sound. Client-safe; the packager checks files with it |
| `crates/packager/src/asset_refs/videos.rs` | Has the developer's own `ffmpeg` convert the videos the engine does not play |
| `placewright_core::video` | What the crates share: `play`, `pause`, the signals, which properties stay on their side, and `Pictures`, the picture each frame and player has now and which player each display shows |
| `crates/script/src/playback/video.rs` | `VideoPlayer`: its methods, its time, its signals, what it is told by the server, and its voice. Which display is wired to it is in `playback/sound/wiring.rs` |
| `crates/client/src/video/` | `Videos`: fetches each video and has its pictures decoded; of a `VideoFrame` it also moves the time, fires the signals and works out how it is heard |
| `crates/native/src/sounds.rs`, `placewright_simulation::SoundLengths` | How long and how large each video is, for a server |
| `crates/scene`, `crates/render` | The interface draws the picture over the background of the frame or the display, with its `UICorner`; `LiveImage::film` puts each new one on the device |

## The file

**Proposed:** a video in a pack is a **WebM file of VP8 pictures and Vorbis sound**.

- **Uploads take MP4 and MOV,** which hold H.264 or HEVC and AAC. Those are patented, and who ships a decoder may owe for it, so the engine has none. The packager [has them converted](#converting).

- **VP8 and not VP9 or AV1.** All three are meant to be free of royalties. VP8 has its makers' patent grant and an agreement with the pool that had claimed patents on it; another pool asks for fees for VP9 and AV1. VP8 is also the quickest to decode without a graphics card, and takes more bytes for the same picture.
- **One decoder for every client.** It is Rust alone, so the browser runs the same one inside the module. The browser's own decoder, WebCodecs, would be a second path with other formats, answers that come later and gaps between browsers.

| Crate | For | Licence |
|---|---|---|
| `vp8-decoder` 0.1 | VP8 | MIT or Apache-2.0, and BSD-3-Clause for what it takes from the reference decoder in RFC 6386 |
| `lewton` 0.10 | Vorbis, as for [sounds](sound.md#clips-in-a-pack) | MIT or Apache-2.0 |

`webm.rs` is our own reader of the container. It takes no size on trust, so a damaged file is an error or a poorer video.

A picture of 1280 by 720 with much movement takes about 4 ms to decode on a desktop processor and 8 ms in a browser. The largest is 4096 by 2304.

## Converting

A video that is not a WebM of VP8 and Vorbis, as an MP4, a MOV, or a WebM of VP9 or AV1, is converted when the game is built, by the `ffmpeg` the developer has installed. PlaceWright has none in it and downloads none. The developer's file is only read; the result is what goes in the pack.

- **Which files.** `FileType` knows MP4 and MOV, WebM and Matroska, AVI, Windows Media, Flash, MPEG streams and Ogg with Theora by their first bytes. `ffmpeg` reads them, not the engine.
- **Which program.** `ffmpeg` on the PATH, or the one `assets.ffmpeg` of the [project file](../packager.md#the-project-file) names. It is asked once for its encoders: one built without `libvpx` or `libvorbis` is refused by name.
- **What it is asked.** `-c:v libvpx -b:v 2M -c:a libvorbis`, of the first pictures and the first sound, with nothing the file says of its making, such as where it was taken. The result is checked as any other video is before it is used. For another quality the developer converts the file by hand and puts the result in its place.
- **Once.** The result is kept in `build/videos` beside the project file, under the hash of the file it was made from and of what was asked, and is used until either changes, with no `ffmpeg` too. The folder may be deleted.
- **`check`** converts nothing. It says of each video that a build converts it, or that it is converted.
- **Without one.** When `ffmpeg` is not there, cannot do it or fails, `check` and `build` say why, where to get it (`https://ffmpeg.org/download.html`) and the command to run by hand. The game is built without that video, as without any file that is not used.

## Playing

`Client::play_videos` runs once a frame, before the sounds, on every `VideoFrame` under a `ScreenGui`, `SurfaceGui` or `BillboardGui` in the player's `PlayerGui`, in `Workspace` or in `CoreGui`. One that is anywhere else stands still.

- **Loading.** A video is fetched when a frame first names it, read once for all that name it, and let go of when none does. When it and its sound are read, `IsLoaded`, `TimeLength` and `Resolution` are set and `Loaded` fires. The frame then shows the picture at its `TimePosition`, playing or not.
- **Time** is the machine's, so a slow frame does not slow the video, and pictures are left out where they cannot be decoded in time. `TimePosition` changes with no `Changed`, as a sound's does. A script may set it at any time, before the video has come too.
- **`Playing`** is what counts: `Play` and `Pause` set it. `Played` and `Paused` fire for a change of it, however it was made.
- **The end.** A `Looped` video starts over and fires `DidLoop`. Another stops, shows its last picture, has `Playing` false and fires `Ended`, not `Paused`.
- **Out of sight.** With a `Visible` or `Enabled` off above it a video goes on and is heard, and is not decoded.
- **Where it is decoded.** The native player gives each video a job at a time on a thread of its own. The browser client decodes between its frames, at most three pictures of each video in a frame.

**Proposed**, as the reference does not say: a video at its end that is played again starts over; naming another video goes back to 0 unless the script set `TimePosition` too; `Play` on one that plays fires nothing.

**Between the sides.** `IsLoaded`, `TimeLength` and `Resolution` are found out by each side. `Playing` and `TimePosition` are not replicated, as documented. **Proposed:** a client is given them once, with the frame itself, so a frame a place saved as playing plays. A server shows nothing and moves no time.

## Hearing

The sound of a video is a voice of the client's [mix](sound.md#the-engine), straight into the device, started anew where the picture is whenever the video starts, jumps or loops. If the two come apart by more than 0.12 seconds it is put right.

On a `SurfaceGui` on a part, its `Adornee` or its parent, a video is heard from the part's `Position`: it fades by `RollOffMode`, `RollOffMinDistance` and `RollOffMaxDistance`, and has the Doppler effect, as a `Sound` in the part would. Anywhere else, on a `BillboardGui` too, it is as loud everywhere, as documented. `Volume` goes from 0 to 100, and 1 plays the file as it is.

The listener is that of every `Sound`: what `SoundService:SetListener` was given, or what the service's properties say. `RolloffScale`, `DistanceFactor` and `DopplerScale` count.

## A `VideoPlayer`

Its picture goes by `Wire` to each `VideoDisplay`, its sound by `Wire` to the [audio instances](sound.md#from-the-tree-to-the-ear), from its one pin `Output`. It has no place and no picture of its own, and works anywhere in the `DataModel`. What follows is as Studio was measured to do it, with two public videos, unless it says **Proposed**.

**Loading.** Nothing loads it but `Play` and `LoadAsync`. `Play` has `IsPlaying` true at once, and the time goes once the video has loaded. `Resolution`, `TimeLength` and `IsLoaded` are then set, in that order.

- `LoadAsync` gives `Success`, for one that has loaded too; `Failure` for one that cannot be had, or for no content; and `Loading` at once while another call waits. Outside the `DataModel` it raises an error.
- `Pause` while `Play` loads stops the loading. `Unload` stops it, sends it to 0 and lets go of the video; who waits in `LoadAsync` waits for ever.
- Another `VideoContent` stops one that has loaded, lets go of it, and keeps `TimePosition`; nothing loads the new one until it is asked for. While `Play` loads, the new one is loaded and played in place of the old; while `LoadAsync` alone loads, the old one is finished.
- **Proposed:** `PlayFailed` fires with `Failure` once for each try, as documented. In Studio it was never seen to fire. `IsPlaying` stays true, as there, and `Play` after a `Pause` tries again.

**Time.** `TimePosition` takes any number, and is brought into the video as it plays. It goes on with no `Changed`. `PlaybackSpeed` goes from 0 to 1 and `Volume` from 0 to 3.

- At the end `IsPlaying` is false, then `DidEnd` fires, and the last picture and `TimePosition` stay. Played again there, it ends again at once: a script sets `TimePosition` to 0 first. `Looping`, it starts over and fires `DidLoop`.
- Outside the `DataModel` the time goes on, and `TimePosition` tells of it once it is back. A clone stands still, with the `TimePosition` of the first.

**The display.** A `VideoDisplay` shows its background alone while it is not wired, or its player has not loaded; then the picture where the player is, playing or not. Of several wired to one display, the one wired last counts, though it has no picture.

- `ScaleType` `Fit` and `Crop` do what they say; `Tile` and `Slice` stretch the picture, as `Stretch` does, so `TileSize` changes nothing.
- A `VideoRectSize` with one side 0 smears a line over the display. Only with both 0 is the whole picture shown.
- A player is decoded once however many displays show it, and not at all while none of them is in sight.

**Sound.** A player is heard only by its wires to an `AudioDeviceOutput`, an `AudioEmitter`, an effect or an analyzer; one wired to none of them is silent. Its pitch falls with `PlaybackSpeed`.

**Between the sides.** A server plays it too: it keeps the time, loads and fires, by the list of lengths in its pack. What its scripts do goes to the clients as a cue, a property no script sees.

- A change of `IsPlaying` by `Play`, `Pause` or `Unload` crosses, and each `TimePosition` a script sets. A `Play` of one that plays there already is no change, so a client that paused its own is not told. Of `Unload` the client hears only that it stopped and went to 0: it keeps the video.
- Each side comes to the end by itself. The server's end stops no client.
- A client that joins late begins at the `TimePosition` the server then has. The time it takes to load is not made up for, so it stays behind by that much.

## Not built

| What | Why |
|---|---|
| A `VideoCapture` as `VideoContent` | It is a recording in the platform's gallery |
| `VideoSampler`, `VideoService` | Scripts cannot read the pictures of a video yet |
| A `VideoRectOffset` or `VideoRectSize` past the edge of the picture drawn with the pixels at the edge, as in Studio | Ours repeats the picture there |
| The sound of a video no longer shown let go of | The output keeps every clip it was given, a sound's too |
