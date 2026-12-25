# Video

Part of the [headless core design](../core-design.md): what a `VideoFrame` plays, from the game's pack to the screen and the ear.

| Where | Does |
|---|---|
| `crates/video` | Reads a WebM file, decodes its pictures and its sound. Client-safe; the packager checks files with it |
| `crates/packager/src/asset_refs/videos.rs` | Has the developer's own `ffmpeg` convert the videos the engine does not play |
| `placewright_core::video` | What the crates share: `play`, `pause`, the signals, which properties stay on their side, and `Pictures`, the picture each frame shows now |
| `crates/client/src/video/` | `Videos`: fetches each video, moves each frame's time, fires its signals, has its pictures decoded, and works out how it is heard |
| `crates/scene`, `crates/render` | The interface draws the picture over the frame's background, with its `UICorner`; `LiveImage::film` puts each new one on the device |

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

The listener is what the properties of `SoundService` say. `RolloffScale`, `DistanceFactor` and `DopplerScale` count.

## Not built

| What | Why |
|---|---|
| `VideoFrame:Play()`, `Pause()` and the events in Luau | The binding in `crates/script` is still to be written. The properties work from scripts: `Playing` plays and pauses |
| `SoundService:SetListener` for videos | The runtime keeps what it was given to itself, so a video is heard from where the properties say |
| A `VideoCapture` as `VideoContent` | It is a recording in the platform's gallery |
| The sound of a video no longer shown let go of | The output keeps every clip it was given, a sound's too |
