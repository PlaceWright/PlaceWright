# The headless core: design

This is the design of the headless core, built in [M3](roadmap.md#m3-headless-core-m). It states the interfaces the crates share, so that each can be built and tested on its own.

The design is in topic files in [design/](design/). Read the one the task needs; the table says which. The pack format and the asset loader are in [packs.md](packs.md).

## Topic files

| File | Read when |
|---|---|
| [values-and-class-data.md](design/values-and-class-data.md) | Working with `Value`, linked properties, what the reflection database leaves out, the table of the script API or the bytes of `SerializeValue` |
| [instance-tree.md](design/instance-tree.md) | Working on the tree, its journal, when what was destroyed is freed, signals, deferred and immediate events, or the observed order of events |
| [scheduler-and-luau.md](design/scheduler-and-luau.md) | Working on the task scheduler, resumption points, the Luau binding or setting properties from scripts |
| [parallel-luau.md](design/parallel-luau.md) | Working on `Actor`, the parallel phase, thread safety, messages between actors or `SharedTable` |
| [place-loading.md](design/place-loading.md) | Loading place files, or the headless `placewright-cli tree` and `run` commands |
| [project-folders.md](design/project-folders.md) | Reading a project folder in Rojo's format, telling which file an instance or property came from, or finding out where Rojo and its documentation differ |
| [joining-files.md](design/joining-files.md) | Joining three versions of a file of instances, as after a git merge: which instances are one, what is asked, and how the result is written |
| [project-assets.md](design/project-assets.md) | Working on assets named by their path in the project, `asset://`, on finding those names in scripts, or on renaming a file with what names it |
| [asset-uploads.md](design/asset-uploads.md) | Working on uploading a project's assets to Roblox, the record of them, or a place written out with their ids |
| [dev-runner.md](design/dev-runner.md) | Working on `placewright-cli dev`: what it watches, how it starts the game again, how its processes end, which file an error is in, roblox-ts and trusting a folder; the inspector and how a built game is kept free of it; breakpoints; several players, and lag |
| [vscode.md](design/vscode.md) | Working on the VS Code extension in `vscode/`, on the link between a running game and a code editor, or on `placewright-cli sourcemap` |
| [tests-and-stories.md](design/tests-and-stories.md) | Working on `placewright-cli test` or on showing interface stories: how Lunit and UI Labs' stories work, how the command runs what never ends, what it writes, and how the `stories` command shows a story, at which sizes and with what kept |
| [rendering.md](design/rendering.md) | Working on the renderer, the frame, lighting and sky, the scene, placeholder images, the windowed player or recorded input |
| [meshes.md](design/meshes.md) | Working on mesh files, `MeshPart`, `SpecialMesh` with a file, `SurfaceAppearance` or posed bones |
| [solid-modelling.md](design/solid-modelling.md) | Working on the boolean operations, unions made by scripts, `GeometryService`, `EditableMesh`, `EditableImage`, or a mesh or image the running game makes |
| [effects.md](design/effects.md) | Working on particles, beams, trails, fire, smoke, sparkles, explosions, local lights, post effects or clouds |
| [loading-screen.md](design/loading-screen.md) | Working on the native player's loading and fault screens, its window's overlay or the join it shows, or on the work a frame spreads out, in the player or the browser |
| [editor-window.md](design/editor-window.md) | Working on the editor: how to run it, its window, the lists its tools are in, its themes and preferences, or how it is tested |
| [editor-saving.md](design/editor-saving.md) | Working on how the editor saves: when it does, what is kept in case it ends first, and the questions it asks |
| [editor-changes.md](design/editor-changes.md) | Working on how the editor changes a place: edits, undo, the properties, the explorer, and the tools that move, turn and resize |
| [editor-assets.md](design/editor-assets.md) | Working on the editor's assets panel, its small pictures, adding or renaming an asset there, or its window for uploading to Roblox |
| [editor-play.md](design/editor-play.md) | Working on who owns an instance in the editor, on Play and Stop, **Keep in project**, the copy of a place that is played, or `placewright-running` between the two |
| [run-log.md](design/run-log.md) | Working on what the native player says when it fails, or finding out why a game stopped: its log, the message box, and what is said of a graphics device that is lost |
| [core-menu.md](design/core-menu.md) | Working on the core menu, its button, fullscreen, or what a game hears while the menu is open |
| [browser-client.md](design/browser-client.md) | Working on the browser client, its page, building it for the web or the browser check |
| [physics.md](design/physics.md) | Working on the Rapier world, keeping it in step with the tree, queries, touches, collision groups or the older movers |
| [pathfinding.md](design/pathfinding.md) | Working on `PathfindingService`, how ways are searched for, what the search is told of the tree, or what it costs |
| [constraints.md](design/constraints.md) | Working on attachments, welds, constraints and movers: how they move parts, how chains hold, what is drawn, what they cost |
| [terrain.md](design/terrain.md) | Working on terrain: the voxel grid, reading `Terrain.SmoothGrid`, the mesh of its surface, or joining three versions |
| [controllers.md](design/controllers.md) | Working on `ControllerManager`, its controllers, sensors, or the wheels of a `VehicleSeat` |
| [character.md](design/character.md) | Working on the `Humanoid`, the character controller, its body, movement or states |
| [rig-and-animation.md](design/rig-and-animation.md) | Working on the rig or clip format, joints, bundled clips, animations from Studio, playback or `IKControl` |
| [players.md](design/players.md) | Working on joining, loading a character, spawn points, health, death or respawning |
| [appearance.md](design/appearance.md) | Working on accessories, clothes, body size or colours, `HumanoidDescription`, or a player's own choice of look |
| [seats-tools-teams.md](design/seats-tools-teams.md) | Working on seats, tools, the backpack, teams, or what a client asks of the server for its character |
| [input-and-camera.md](design/input-and-camera.md) | Working on input, `UserInputService`, the host's side of a frame or value arithmetic |
| [client-scripts.md](design/client-scripts.md) | Working on where client scripts run, the starter containers or the default control, camera, animation and sounds scripts |
| [tweens.md](design/tweens.md) | Working on easing curves, `TweenService`, or `GuiObject:TweenPosition` and its like |
| [game-models.md](design/game-models.md) | Loading a game's own models by asset id, for scripts and descriptions, or on what a pack says of assets, bundles, outfits and users: what the pack holds, and the calls that bring it to a game |
| [sound.md](design/sound.md) | Working on sound: `Sound`, its groups and effects, the audio instances and their wires, the mix and the engine that renders it, the native or browser output, or the characters' sounds |
| [video.md](design/video.md) | Working on `VideoFrame`, `VideoPlayer` or `VideoDisplay`, the format of a video, its decoder, or how a video keeps time and is heard |
| [interaction.md](design/interaction.md) | Working on `ClickDetector`, `ProximityPrompt` or `DragDetector` |
| [chat.md](design/chat.md) | Working on the chat: channels, commands, delivery, the filter, the window or the bubbles |
| [text.md](design/text.md) | Working on text: fonts and which family is drawn with which, rich text, wrapping, `TextScaled`, truncation, carets or glyph images |
| [gui.md](design/gui.md) | Working on the interface: `StarterGui`, layout, GUIs in the world, drawing order, pointer input, typing or the painter |
| [highlight.md](design/highlight.md) | Working on `Highlight`: what it marks, how its fill and outline are drawn, the limit and what it costs |
| [transport.md](design/transport.md) | Working on the transport interface, the message frame, the loopback or the transport conformance checks |
| [quic-and-webtransport.md](design/quic-and-webtransport.md) | Working on QUIC, WebTransport, certificates and server addresses, or the browser's transport and its checks |
| [websocket.md](design/websocket.md) | Working on the WebSocket route, the coordinator's relays, how a client chooses its route, or what the host is told of it |
| [roles.md](design/roles.md) | Working on the role traits, ids, the coordinator, its link, the launcher or how the player wires the roles |
| [teleports.md](design/teleports.md) | Working on `TeleportService`, reserved servers, teleport data, or how a player goes from one game server to another |
| [tickets-and-build-id.md](design/tickets-and-build-id.md) | Working on join tickets or the build id |
| [data-store.md](design/data-store.md) | Working on the data store, the SQLite store or the Postgres store |
| [messaging-and-memory-store.md](design/messaging-and-memory-store.md) | Working on the messaging and memory store roles or Redis |
| [store-services.md](design/store-services.md) | Working on `DataStoreService`, `MemoryStoreService` or `MessagingService` in Luau, the encoding of their values, or which stores a game server is given |
| [web-services.md](design/web-services.md) | Working on `HttpService`, `ContentProvider`, `Debris`, `TextService`, `EncodingService`, `SerializationService`, `ReflectionService`, secrets, the text filter, or what a game server may reach outside the game |
| [localization.md](design/localization.md) | Working on `LocalizationService`, tables, translators, the interface's words in the player's language, or how that language is known |
| [identity.md](design/identity.md) | Working on the identity role: guest keys, accounts, sessions, user records or the login wire |
| [account-deletion.md](design/account-deletion.md) | Working on how a player's account is deleted, or on anything the game keeps about a player: what becomes of each thing, what is kept and why, saved data, bans, the page for it |
| [login-screen.md](design/login-screen.md) | Working on the ways to log in, the login screen, Steam's and Google's pages, the kept login or Logoff, or setting them up for a game |
| [subscriptions.md](design/subscriptions.md) | Working on what is paid each month, Roblox Premium, `PromptBulkPurchase`, or the thread that looks after renewals |
| [purchase-relay.md](design/purchase-relay.md) | Working on purchases in the single-player game: the relay, its protocol, the hosts it runs on, or adding a host |
| [google-play.md](design/google-play.md) | Working on purchases on Android: Google Play's billing on the server and in the single-player game, the app's store and its stand-in on a phone, the products in Play Console, or uploading a game there |
| [purchases.md](design/purchases.md) | Working on `MarketplaceService`, orders, prices, the prompt, PayPal, or adding a payment provider |
| [server-executable.md](design/server-executable.md) | Working on `placewright-server`, its `run` command or the launcher's control lines |
| [admin-panel.md](design/admin-panel.md) | Working on the web panel a host runs their game from: its screens, its login, bans, or asking a game server to do something. Partly proposed; all its screens are built |
| [http-api.md](design/http-api.md) | Working on the coordinator's HTTP API or the game key |
| [tier-guard.md](design/tier-guard.md) | Working on the tier check guard test, or on code it flags |
| [client-and-server.md](design/client-and-server.md) | Working on replication: which side does what, the messages, joining a server, leaving, a frame of both sides |
| [streaming.md](design/streaming.md) | Working on `StreamingEnabled`: which instances a client has, pausing, foci, models seen from afar |
| [characters-over-the-wire.md](design/characters-over-the-wire.md) | Working on a client's own character across the boundary, movement limits, loose parts or other players' characters |
| [remotes.md](design/remotes.md) | Working on remote events and functions, bindables, kicking a player, the ping, or `game.Loaded` and the default loading screen |
| [android-outputs.md](design/android-outputs.md) | Working on the APK or the bundle for Google Play: the template they are made from, where the player finds the pack, the signing key, or checking them with Google's tools |
| [android-player.md](design/android-player.md) | Working on what the player does on a phone: its screen and the camera in it, Back, the keyboard on the screen, leaving the app and coming back, or the clock a whole game counts by |
| [to-verify.md](design/to-verify.md) | Checking behaviour against Studio; it lists what is still to verify, by number |
| [known-gaps.md](design/known-gaps.md) | Planning work or meeting a limit; it lists what is not built yet, by number |

## Crates

| Crate | Depends on | Client-safe |
|---|---|---|
| `placewright-core` | Nothing of ours, and nothing from `rbx-dom` | Yes |
| `placewright-classdata` | core, terrain, `rbx_reflection`, `rbx_reflection_database`, `rbx_types`; for `wasm32` only, `getrandom` | Yes |
| `placewright-script` | core, classdata, rig, gui, interact, chat, text, players, roles, sound, terrain, mesh, solid, path, pack, `mlua` with the `luau` feature, `mlua-sys` with `luau-codegen` but for `wasm32`, `cc` to build with, `rbx_types`, `base64`, `blake2`, `blake3`, `md-5`, `sha1`, `sha2`, `unicode-normalization`, `unicode-segmentation`, `zstd` | Yes |
| `placewright-place` | core, classdata, rig, replication, mesh, solid, pack, `rbx_dom_weak`, `rbx_binary`, `rbx_xml`, `rbx_types`, `rbx_reflection_database`, `image`, `claxon`, `skrifa`, `serde_json` | No |
| `placewright-project` | core, classdata, place, terrain, replication, transport, `rbx_types`, `rbx_dom_weak`, `rbx_reflection`, `serde_json`, `toml_edit`, `globset`, `csv`, `sha2` | No |
| `placewright-mesh` | Nothing | Yes |
| `placewright-solid` | core, mesh | Yes |
| `placewright-render` | mesh, `wgpu`; for `wasm32` only, `wasm-bindgen`, `wasm-bindgen-futures` and `js-sys` | Yes |
| `placewright-scene` | core, classdata, gui, text, render, pack, terrain, mesh, `rbx_types` | Yes |
| `placewright-physics` | core, terrain, mesh, `rapier3d` | Yes |
| `placewright-terrain` | Nothing | Yes |
| `placewright-path` | Nothing | Yes |
| `placewright-character` | core, physics | Yes |
| `placewright-rig` | core | Yes |
| `placewright-starter` | core | Yes |
| `placewright-players` | core, rig, `serde_json` | Yes |
| `placewright-sound` | `lewton`, `nanomp3` | Yes |
| `placewright-video` | sound, `vp8-decoder` | Yes |
| `placewright-text` | `skrifa`, `harfrust`, `ab_glyph_rasterizer`, `unicode-bidi`, `unicode-segmentation` | Yes |
| `placewright-gui` | core, classdata, text, `unicode-segmentation` | Yes |
| `placewright-interact` | core, classdata, gui, `rbx_types` | Yes |
| `placewright-chat` | core, classdata, gui, `rbx_types` | Yes |
| `placewright-transport` | `crc32fast`; for `wasm32` only, `wasm-bindgen`, `wasm-bindgen-futures` and `js-sys` | Yes |
| `placewright-quic` | transport, `quinn`, `wtransport`, `rustls`, `rcgen`, `ring`, `tokio`, `bytes`, `time` | No |
| `placewright-websocket` | transport, quic, http1, `tokio-tungstenite`, `tokio`, `tokio-rustls`, `futures-util`, `rustls` | No |
| `placewright-replication` | core, terrain, transport | Yes |
| `placewright-pack` | roles, `sha2`, `miniz_oxide`, `png`, `zune-jpeg`, `bcdec_rs`, `astc-decode` | Yes |
| `placewright-assets` | core, classdata, mesh, render, scene, rig, replication, pack, sound, text, http1, native | No |
| `placewright-roles` | Nothing | Yes |
| `placewright-payments` | roles, `toml_edit`, `serde_json`, `base64`, `getrandom`, `ed25519-dalek`, `ring`, `sha2`, `rustls`, `ureq` | No |
| `placewright-native` | core, classdata, roles, payments, pack, place, players, sound, text, video, `serde_json`, `toml_edit`, `memmap2`; on Windows, `windows-sys` and `windows`; elsewhere, `rustix`, and on Android `ndk-sys` | No |
| `placewright-datasql` | roles | No |
| `placewright-store` | datasql, native, roles, login, `sqlx` with SQLite, `tokio`, `getrandom`; on Windows, `windows-sys` | No |
| `placewright-netstore` | datasql, native, roles, `sqlx` with Postgres, `tokio`, `redis`, `futures-util` | No |
| `placewright-web` | roles, `ureq`, `url`, `rustls`, `flate2`, `serde_json`, `toml_edit` | No |
| `placewright-ticket` | roles, transport, `ed25519-dalek`, `getrandom` | No |
| `placewright-login` | roles, transport, `ed25519-dalek` without `rand_core`, `sha2`, `base64` | Yes |
| `placewright-identity` | roles, login, pack, `getrandom`, `argon2`, `sha2`, `base64`, `ring`, `ureq`, `rustls`, `serde_json` | No |
| `placewright-packager` | apk, core, classdata, place, project, rig, script, pack, assets, native, roles, payments, sound, video, mesh, physics, render, simulation, http1, http, `serde_json`, `toml_edit`, `miniz_oxide`, `crc32fast`, `editpe`, `intel_tex_2`, `ctt-astcenc`, `vorbis_rs` | No |
| `placewright-admin` | roles, native, http, `axum`, `tokio`, `tokio-rustls`, `rustls`, `sqlx` with SQLite, `serde`, `serde_json`, `argon2`, `getrandom`, `sha2`, `url` | No |
| `placewright-apk` | native, pack, `base64`, `crc32fast`, `getrandom`, `miniz_oxide`, `rcgen`, `ring`, `rsa`, `rustls` | No |
| `placewright-download` | native, pack, roles, `ureq`, `rustls`, `flate2`, `serde_json`; on Windows and macOS, `keyring` | No |
| `placewright-upload` | packager, place, pack, download, native, sound, core, `sha2`, `serde_json` | No |
| `placewright-wizard` | packager, project, pack, download, native, roles, payments, `eframe`, `egui`, `rfd`, `modern-egui` | No |
| `placewright-editor` | core, classdata, place, project, roles, client, gui, scene, render, view, pack, packager, assets, download, upload, native, running, `egui`, `egui-winit`, `winit`, `rfd`, `toml_edit`, `pollster` | No |
| `placewright-cli` | core, classdata, script, place, project, simulation, roles, pack, assets, native, packager, payments, stories, `ctrlc`, `notify`, `serde_json` | No |
| `placewright-stories` | core, classdata, script, project, simulation, roles, client, gui, scene, render, view, pack, assets, native, `egui`, `egui-winit`, `winit`, `pollster`, `serde_json` | No |
| `placewright-http1` | Nothing | No |
| `placewright-http` | http1, native, roles, login, `rustls`, `rustls-webpki`, `webpki-roots`, `rcgen`, `ring`, `sha2`, `serde`, `serde_json` | No |
| `placewright-simulation` | core, classdata, script, interact, chat, physics, character, rig, replication, pack, mesh, sound | Yes |
| `placewright-client` | core, classdata, script, interact, chat, gui, character, players, starter, transport, replication, roles, simulation, pack, sound, video | Yes |
| `placewright-view` | client, core, gui, pack, render, roles, scene, script, simulation, text | Yes |
| `placewright-browser` | core, client, view, gui, render, scene, script, starter, transport, pack, rig, roles, login, sound, `wgpu`, `wasm-bindgen`, `wasm-bindgen-futures`, `js-sys`, `web-sys`, `getrandom`; for `wasm32` alone, and empty for any other target | Yes |
| `placewright-server` | core, classdata, script, character, simulation, starter, transport, replication, roles, pack, native, project, payments, store, netstore, web, ticket, quic, websocket, http, login, identity, admin, `axum`, `hyper`, `hyper-util`, `tokio`, `tokio-rustls`, `tokio-tungstenite`, `rustls`, `serde_json`, `toml_edit`, `ctrlc`, `rpassword`. Never render, scene, `wgpu` or `winit`; `scripts/check.sh` fails if they reach it | No |
| `placewright-player` | core, classdata, script, place, project, render, scene, rig, starter, transport, replication, roles, store, web, ticket, server, client, view, gui, text, quic, websocket, http, login, identity, pack, assets, native, payments, simulation, sound, `winit`, `cpal`, `arboard`, `gilrs`, `egui`, `pollster`, `rustls`, `toml_edit`, `getrandom`; on Windows, `windows` and `windows-sys` | No |
| `placewright-inspect` | core, classdata, script, project, replication, server, client, simulation, native, player, running, `egui`, `mlua`, `getrandom`, `serde`, `serde_json`; nothing depends on it, as [a built game has no inspector](design/dev-runner.md#a-built-game-has-none) | No |
| `placewright-running` | core, classdata, replication, transport, native, `serde`, `serde_json`, `getrandom`; [only the editor and `placewright-inspect` have it](design/editor-play.md#between-the-game-and-the-editor) | No |
| `placewright-dev` | nothing; runs the scripts in `scripts/` for the cargo aliases in `.cargo/config.toml` | No |
| `placewright-testkit` | core, classdata, place, pack, transport, `rbx_binary`, `rbx_dom_weak`, `rbx_reflection_database`, `rbx_types`; `placewright-testworld` beside it has the world with a simulation, on script, physics and character, and `placewright-testkeys` the RSA keys. `placewright-unify` has no code: it [turns on the features](../../scripts/unify-features.py) of other people's crates that the whole workspace does. Dev-dependencies only: nothing that ships links it | No |

The core owns its value type, its class data structures and its tree. `rbx-dom` types stop at the classdata, place and project crates: the first two convert them. That keeps the core ours: its values can gain a wire format for replication without waiting on another project.

A crate with several topics keeps a folder in `src` for each: the file with the folder's own name is its `mod.rs`, a shader lies beside the code it belongs to, and `lib.rs` re-exports what the crate offers, so a path outside the crate names no folder. A small crate stays flat.

Each game and each side of it is single-threaded. Shared state is `Rc<RefCell<..>>`; nothing needs `Send`. A game server and a client share none of it, and the player runs each server on a thread of its own, and draws on another; what is long and needs no tree, such as decoding, meshing and making pipelines, a crate hands to the threads its host gives it (`Runner`). See [client and server](design/client-and-server.md).
