# The headless core: design

This is the design of the headless core, built in [M3](roadmap.md#m3-headless-core-m). It states the interfaces the crates share, so that each can be built and tested on its own.

The design is in topic files in [design/](design/). Read the one the task needs; the table says which. The pack format and the asset loader are in [packs.md](packs.md).

## Topic files

| File | Read when |
|---|---|
| [values-and-class-data.md](design/values-and-class-data.md) | Working with `Value`, linked properties, what the reflection database leaves out, the table of the script API or the bytes of `SerializeValue` |
| [instance-tree.md](design/instance-tree.md) | Working on the tree, its journal, signals, deferred and immediate events, or the observed order of events |
| [scheduler-and-luau.md](design/scheduler-and-luau.md) | Working on the task scheduler, resumption points, the Luau binding or setting properties from scripts |
| [place-loading.md](design/place-loading.md) | Loading place files, or the headless `placewright-cli tree` and `run` commands |
| [rendering.md](design/rendering.md) | Working on the renderer, the frame, lighting and sky, the scene, placeholder images, the windowed player or recorded input |
| [meshes.md](design/meshes.md) | Working on mesh files, `MeshPart`, `SpecialMesh` with a file, `SurfaceAppearance` or posed bones |
| [solid-modelling.md](design/solid-modelling.md) | Working on the boolean operations, unions made by scripts, `GeometryService`, `EditableMesh`, `EditableImage`, or a mesh or image the running game makes |
| [effects.md](design/effects.md) | Working on particles, beams, trails, fire, smoke, sparkles, explosions, local lights, post effects or clouds |
| [loading-screen.md](design/loading-screen.md) | Working on the native player's loading and fault screens, its window's overlay or the join it shows, or on the work a frame spreads out, in the player or the browser |
| [core-menu.md](design/core-menu.md) | Working on the core menu, its button, fullscreen, or what a game hears while the menu is open |
| [browser-client.md](design/browser-client.md) | Working on the browser client, its page, building it for the web or the browser check |
| [physics.md](design/physics.md) | Working on the Rapier world, keeping it in step with the tree, queries, touches, collision groups or the older movers |
| [pathfinding.md](design/pathfinding.md) | Working on `PathfindingService`, how ways are searched for, what the search is told of the tree, or what it costs |
| [constraints.md](design/constraints.md) | Working on attachments, welds, constraints and movers: how they move parts, how chains hold, what is drawn, what they cost |
| [terrain.md](design/terrain.md) | Working on terrain: the voxel grid, reading `Terrain.SmoothGrid`, or the mesh of its surface |
| [controllers.md](design/controllers.md) | Working on `ControllerManager`, its controllers, sensors, or the wheels of a `VehicleSeat` |
| [character.md](design/character.md) | Working on the `Humanoid`, the character controller, its body, movement or states |
| [rig-and-animation.md](design/rig-and-animation.md) | Working on the rig or clip format, joints, bundled clips, animations from Studio or playback |
| [players.md](design/players.md) | Working on joining, loading a character, spawn points, health, death or respawning |
| [appearance.md](design/appearance.md) | Working on accessories, clothes, body size or colours, `HumanoidDescription`, or a player's own choice of look |
| [seats-tools-teams.md](design/seats-tools-teams.md) | Working on seats, tools, the backpack, teams, or what a client asks of the server for its character |
| [input-and-camera.md](design/input-and-camera.md) | Working on input, `UserInputService`, the host's side of a frame or value arithmetic |
| [client-scripts.md](design/client-scripts.md) | Working on where client scripts run, the starter containers or the default control, camera, animation and sounds scripts |
| [tweens.md](design/tweens.md) | Working on easing curves, `TweenService`, or `GuiObject:TweenPosition` and its like |
| [game-models.md](design/game-models.md) | Loading a game's own models by asset id, for scripts and descriptions, or on what a pack says of assets, bundles, outfits and users: what the pack holds, and the calls that bring it to a game |
| [sound.md](design/sound.md) | Working on sound: `Sound`, its groups and effects, the audio instances and their wires, the mix and the engine that renders it, the native or browser output, or the characters' sounds |
| [video.md](design/video.md) | Working on `VideoFrame`, the format of a video, its decoder, or how a video keeps time and is heard |
| [interaction.md](design/interaction.md) | Working on `ClickDetector`, `ProximityPrompt` or `DragDetector` |
| [chat.md](design/chat.md) | Working on the chat: channels, commands, delivery, the filter, the window or the bubbles |
| [text.md](design/text.md) | Working on text: fonts and which family is drawn with which, rich text, wrapping, `TextScaled`, truncation, carets or glyph images |
| [gui.md](design/gui.md) | Working on the interface: `StarterGui`, layout, GUIs in the world, drawing order, pointer input, typing or the painter |
| [highlight.md](design/highlight.md) | Working on `Highlight`: what it marks, how its fill and outline are drawn, the limit and what it costs |
| [transport.md](design/transport.md) | Working on the transport interface, the message frame, the loopback or the transport conformance checks |
| [quic-and-webtransport.md](design/quic-and-webtransport.md) | Working on QUIC, WebTransport, certificates and server addresses, or the browser's transport and its checks |
| [roles.md](design/roles.md) | Working on the role traits, ids, the coordinator, its link, the launcher or how the player wires the roles |
| [teleports.md](design/teleports.md) | Working on `TeleportService`, reserved servers, teleport data, or how a player goes from one game server to another |
| [tickets-and-build-id.md](design/tickets-and-build-id.md) | Working on join tickets or the build id |
| [data-store.md](design/data-store.md) | Working on the data store, the SQLite store or the Postgres store |
| [messaging-and-memory-store.md](design/messaging-and-memory-store.md) | Working on the messaging and memory store roles or Redis |
| [store-services.md](design/store-services.md) | Working on `DataStoreService`, `MemoryStoreService` or `MessagingService` in Luau, the encoding of their values, or which stores a game server is given |
| [web-services.md](design/web-services.md) | Working on `HttpService`, `ContentProvider`, `Debris`, `TextService`, `EncodingService`, `SerializationService`, `ReflectionService`, secrets, the text filter, or what a game server may reach outside the game |
| [localization.md](design/localization.md) | Working on `LocalizationService`, tables, translators, the interface's words in the player's language, or how that language is known |
| [identity.md](design/identity.md) | Working on guests, guest keys, login or the login wire |
| [server-executable.md](design/server-executable.md) | Working on `placewright-server`, its `run` command or the launcher's control lines |
| [http-api.md](design/http-api.md) | Working on the coordinator's HTTP API or the game key |
| [tier-guard.md](design/tier-guard.md) | Working on the tier check guard test, or on code it flags |
| [client-and-server.md](design/client-and-server.md) | Working on replication: which side does what, the messages, joining a server, leaving, a frame of both sides |
| [streaming.md](design/streaming.md) | Working on `StreamingEnabled`: which instances a client has, pausing, foci, models seen from afar |
| [characters-over-the-wire.md](design/characters-over-the-wire.md) | Working on a client's own character across the boundary, movement limits, loose parts or other players' characters |
| [remotes.md](design/remotes.md) | Working on remote events and functions, bindables, kicking a player, the ping, or `game.Loaded` and the default loading screen |
| [to-verify.md](design/to-verify.md) | Checking behaviour against Studio; it lists what is still to verify, by number |
| [known-gaps.md](design/known-gaps.md) | Planning work or meeting a limit; it lists what is not built yet, by number |

## Crates

| Crate | Depends on | Client-safe |
|---|---|---|
| `placewright-core` | Nothing of ours, and nothing from `rbx-dom` | Yes |
| `placewright-classdata` | core, terrain, `rbx_reflection`, `rbx_reflection_database`, `rbx_types`; for `wasm32` only, `getrandom` | Yes |
| `placewright-script` | core, classdata, rig, gui, interact, chat, text, players, roles, sound, terrain, mesh, solid, path, pack, `mlua` with the `luau` feature, `rbx_types`, `base64`, `blake2`, `blake3`, `md-5`, `sha1`, `sha2`, `unicode-normalization`, `unicode-segmentation`, `zstd` | Yes |
| `placewright-place` | core, classdata, rig, replication, mesh, solid, pack, `rbx_dom_weak`, `rbx_binary`, `rbx_xml`, `rbx_types`, `rbx_reflection_database`, `image`, `claxon`, `skrifa`, `serde_json` | No |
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
| `placewright-replication` | core, terrain, transport | Yes |
| `placewright-pack` | `sha2`, `miniz_oxide`, `png`, `zune-jpeg` | Yes |
| `placewright-assets` | core, classdata, mesh, render, scene, rig, replication, pack, sound, text, http1, native | No |
| `placewright-roles` | Nothing | Yes |
| `placewright-native` | core, classdata, roles, pack, place, players, sound, `serde_json` | No |
| `placewright-datasql` | roles | No |
| `placewright-store` | datasql, native, roles, login, `sqlx` with SQLite, `tokio`, `getrandom`; on Windows, `windows-sys` | No |
| `placewright-netstore` | datasql, native, roles, `sqlx` with Postgres, `tokio`, `redis`, `futures-util` | No |
| `placewright-web` | roles, `ureq`, `url`, `rustls`, `flate2`, `serde_json`, `toml_edit` | No |
| `placewright-ticket` | roles, transport, `ed25519-dalek`, `getrandom` | No |
| `placewright-login` | roles, transport, `ed25519-dalek` without `rand_core` | Yes |
| `placewright-identity` | roles, login, `getrandom` | No |
| `placewright-packager` | core, classdata, place, rig, script, pack, assets, native, sound, video, mesh, http1, http, `serde_json`, `toml_edit`, `miniz_oxide`, `crc32fast`, `editpe` | No |
| `placewright-download` | native, pack, `ureq`, `rustls`, `flate2`, `serde_json` | No |
| `placewright-wizard` | packager, pack, download, native, roles, `eframe`, `egui`, `rfd`, `modern-egui`; on Windows and macOS, `keyring` | No |
| `placewright-cli` | core, classdata, script, place, simulation, roles, pack, assets, native, packager | No |
| `placewright-http1` | Nothing | No |
| `placewright-http` | http1, native, roles, login, `rustls`, `rustls-webpki`, `rcgen`, `ring`, `sha2`, `serde`, `serde_json` | No |
| `placewright-simulation` | core, classdata, script, interact, chat, physics, character, rig, replication, pack, mesh, sound | Yes |
| `placewright-client` | core, classdata, script, interact, chat, gui, character, players, starter, transport, replication, roles, simulation, pack, sound, video | Yes |
| `placewright-view` | client, gui, pack, render, roles, scene, script, simulation | Yes |
| `placewright-browser` | core, client, view, gui, render, scene, script, starter, transport, pack, rig, roles, login, sound, `wgpu`, `wasm-bindgen`, `wasm-bindgen-futures`, `js-sys`, `web-sys`, `getrandom`; for `wasm32` alone, and empty for any other target | Yes |
| `placewright-server` | core, classdata, script, character, simulation, starter, transport, replication, roles, pack, native, store, netstore, web, ticket, quic, http, login, identity, `axum`, `tokio`, `tokio-rustls`, `rustls`, `serde_json`, `toml_edit`, `ctrlc`. Never render, scene, `wgpu` or `winit`; `scripts/check.sh` fails if they reach it | No |
| `placewright-player` | core, classdata, script, place, render, scene, rig, starter, transport, replication, roles, store, web, ticket, server, client, view, gui, quic, http, login, identity, pack, assets, native, simulation, sound, `winit`, `cpal`, `arboard`, `gilrs`, `egui`, `pollster`, `rustls`, `toml_edit`; on Windows, `windows` and `windows-sys` | No |
| `placewright-dev` | nothing; runs the scripts in `scripts/` for the cargo aliases in `.cargo/config.toml` | No |
| `placewright-testkit` | core, classdata, place, pack, transport, `rbx_binary`, `rbx_dom_weak`, `rbx_reflection_database`, `rbx_types`; with its `world` feature, script, physics and character. A dev-dependency only: nothing that ships links it | No |

The core owns its value type, its class data structures and its tree. `rbx-dom` types stop at the classdata and place crates, which convert them. That keeps the core ours: its values can gain a wire format for replication without waiting on another project.

A crate with several topics keeps a folder in `src` for each: the file with the folder's own name is its `mod.rs`, a shader lies beside the code it belongs to, and `lib.rs` re-exports what the crate offers, so a path outside the crate names no folder. A small crate stays flat.

Each game and each side of it is single-threaded. Shared state is `Rc<RefCell<..>>`; nothing needs `Send`. A game server and a client share none of it, and the player runs each server on a thread of its own; see [client and server](design/client-and-server.md).
