# PlaceWright: development roadmap

Status: **Proposed.** Nothing here is settled until it is confirmed.

This roadmap turns the [build order](project-overview.md#build-order) and the [place ladder](project-overview.md#after-version-1-the-place-ladder) into milestones with exit tests. The overview stays the source for what is decided; if the two disagree, the overview wins.

There are no dates. Team size and hours are not known, so each milestone carries a rough relative size instead (S, M, L, XL). These sizes are estimates, not commitments.

## Section map

1. [At a glance](#at-a-glance)
2. [Before any code](#before-any-code)
3. [Version 1 milestones](#version-1-milestones)
4. [Beside version 1](#beside-version-1)
5. [Tracks that run alongside](#tracks-that-run-alongside)
6. [Gates](#gates)
7. [Owner decisions and when they are needed](#owner-decisions-and-when-they-are-needed)
8. [Risks](#risks)
9. [After version 1](#after-version-1)

## At a glance

| Milestone | Result | Size | Depends on |
|---|---|---|---|
| M1 Inspect the Baseplate | The version 1 requirement list | S | Owner saves the file |
| M2 Spikes | Luau in WebAssembly and `wgpu` in window and browser, proven or ruled out | S | Nothing |
| M3 Headless core | The Baseplate loads and a Luau script runs, no window | M | M1, M2 |
| M4 Single-player window | Walk, jump, camera and respawn on Windows | XL | M3, original assets |
| M5 All roles in-process | Coordinator, launcher, data store and ticketed join over loopback | L | M4 |
| M6 Split client and server | Two Windows clients see each other on a remote server | L | M5 |
| M7 Browser client | A browser player joins the same server | L | M2, M6 |
| M8 Packager | One command produces every output mode | M | M7 |
| M9 Developer wizard | A window that asks for the places and the outputs wanted, then builds | M | M8 |
| M10 Many machines | A second machine hosts a second server | M | M6, M8 |
| M11 Android | The single-player game and the client on phones, selling through Google Play | XL | M6, M8, M9 |
| M12 Server admin panel | A host watches and runs their game from a web page behind a login | L | M6, M8, M10 |
| M13 Project folders | A game of several places is built from Rojo folders, with no Rojo | M | M8 |
| M14 Dev runner | A programmer's daily work needs no Studio | L | M13 |
| M15 Editor | A world is built, changed and merged without Studio | XL | M13, and M14 slices 1, 4 and 7 |
| M16 Plugins | Anyone can add tools to the editor, safely | L | M15 slices 1 to 4 |

M1 and M2 can run in parallel. M7 and M10 can overlap once M6 is done, and M9 and M10 can overlap once M8 is done. Everything else is in sequence.

## Before any code

1. **Start the name checks** (crates.io, GitHub organisation, domains, trademark registers). They cost nothing and matter more now that the repo is public.
## Version 1 milestones

Every milestone is proven on the default Baseplate and leaves something that runs. Each is cut into slices, done in order. A slice is finished when its **Check** passes, and the last slice of a milestone is its exit test. The numbered criteria are the six in [Version 1 is done when](project-overview.md#the-version-1-target-the-default-baseplate).

### M1: Inspect the Baseplate (S)

Slices:

1. **Save the file.** The owner saves a new Baseplate place from Studio in both formats (`.rbxl` and `.rbxlx`) and records the Studio version and date. **Check:** both files exist and open in an existing reader.
2. **List the instances.** Every instance, its class and every property that is not at its default. **Check:** the listing matches the Explorer tree in Studio.
3. **Classify the asset references.** Each asset id or content path, what it is, and whether it is Roblox-owned and so needs an original replacement. **Check:** no reference is left unclassified.
4. **List what the file does not contain.** From public documentation, what is injected at run time: character, controls, camera, animations, default sky. **Check:** each item names the PlaceWright replacement that will stand in for it.
5. **Write the requirement doc.** The classes, properties and services the runtime must support, and the asset list for the asset track. **Check:** the owner signs it off as the version 1 scope.
- **Exit test:** a checked-in doc that lists the contents and the replacements needed. This list becomes the scope for M3, M4 and the asset track.
- **Note:** the place is in the repo as an XML fixture, `fixtures/places/01-baseplate/Baseplate.rbxlx`; the binary file is not committed.

### M2: Spikes (S)

Slices 1, 2 and 4 are independent and can be done in any order.

1. **Luau in WebAssembly.** Build Luau through `mlua` for the browser and run a script. **Check:** a page runs a Luau script that loops, yields and returns a value; the build steps and binary size are written down.
2. **`wgpu` in a Windows window.** **Check:** a triangle draws and the window resizes.
3. **The same code in a browser.** The triangle from slice 2, built for WebAssembly without a second code path. **Check:** it draws; the browsers tried and their results are written down.
4. **WebTransport.** A browser connects to a `quinn`-based endpoint that also accepts a native QUIC client. This is the third unproven piece the browser client depends on. **Check:** both clients send a message and get it echoed; certificate handling for local development is written down.
5. **Write-up.** For each spike: keep the choice, or the fallback and its cost. **Check:** the owner has what is needed to confirm `mlua`, `wgpu` and WebTransport.
- **Exit test:** each spike either works, or has a written fallback. Spike code is thrown away.
- **Result:** all four passed and `mlua`, `wgpu`, `quinn` and WebTransport are confirmed. See [spikes.md](spikes.md), including what is [not yet tested](spikes.md#not-yet-tested).

### M3: Headless core (M)

Slices:

1. **Workspace and CI.** The crate layout, with client-side crates kept free of threads, files and sockets from the first commit. **Check:** CI builds every crate natively and the client-side crates for WebAssembly, and runs an empty test suite.
2. **Place loading.** Read the Baseplate with `rbx-dom`. **Check:** a command prints the instance tree, and it matches the M1 listing.
3. **Instances and properties.** Our own DataModel: the classes on the M1 list, typed properties, parent and child links, the services the Baseplate uses. Class data comes from the public API dump. **Check:** the loaded Baseplate is held in our tree and every M1 property reads back correctly.
4. **Signals.** Property change, child added and removed, and connect and disconnect. **Check:** tests in Rust change the tree and see the events in order.
5. **Luau binding.** Scripts see instances, properties, methods and signals, and nothing of the host. **Check:** a script reads and sets a property and reacts to a signal; a script that tries to reach files or sockets finds no such API.
6. **Task scheduler.** A fixed-step loop, with waiting, spawning, deferring and the per-step signal. **Check:** a script that waits and spawns resumes in the right order and at the right step.
7. **Script running.** Scripts in the tree start on load; modules load through `require`. **Check:** the exit test below.
- **Exit test:** a command loads the Baseplate, prints its instance tree, and runs a test script that reads and changes a property and waits on the scheduler. The same core builds for WebAssembly.
- **Sets up:** the test harness and CI (see [tracks](#tracks-that-run-alongside)).
- **Result:** the exit test passes on both Baseplate files, and every client-safe crate builds for WebAssembly. The design, its unverified points and its known gaps are in [core-design.md](core-design.md), with the unverified points in [design/to-verify.md](design/to-verify.md) and the gaps in [design/known-gaps.md](design/known-gaps.md).

### M4: Single-player window, Windows (XL)

The largest milestone. Slices:

1. **Window and renderer interface.** A window, the frame loop driving the M3 scheduler, and our renderer interface over `wgpu`. **Check:** the window opens, clears to a colour and closes cleanly.
2. **Parts.** Draw the parts in the DataModel with size, position, colour and the baseplate texture, seen through a free camera. **Check:** the baseplate and spawn location appear; changing a part's property from a script changes the picture.
3. **Sky and sun.** The original sky, one sun with shadows, and the lighting properties on the M1 list. **Check:** criterion 2: the scene is recognisably the Baseplate.
4. **Physics.** Rapier behind our interface, stepped from the scheduler; parts as colliders; a capsule body. **Check:** a capsule dropped above the baseplate lands and rests, and one dropped past the edge keeps falling.
5. **Character controller.** The Humanoid's movement in the engine: walk towards a direction, jump, stay upright. **Check:** a test script sets a move direction and a jump, and the capsule walks and jumps.
6. **Input and camera API.** The script APIs for keyboard, mouse and the camera that the default scripts need. **Check:** a test script prints key and mouse events and moves the camera.
7. **Default control and camera scripts.** Written in Luau against our own API. **Check:** the capsule is driven with the keyboard, and the mouse turns a follow camera.
8. **Rig and animation.** The original default rig, joints, animation playback, and the default animation script choosing walk, jump, fall or idle. **Check:** the rig replaces the capsule and animates to match its movement.
9. **Spawn and respawn.** Spawn at the spawn location; falling below the kill height or dying respawns. **Check:** criterion 4.
10. **Feel pass.** Tune walk speed, jump height, camera distance and smoothing. **Check:** the exit test below, and the owner finds it pleasant to play.

- **Exit test:** criteria 2, 3 and 4, in a Windows window.
- **Progress:** slices 1 to 9 are built. Slice 10, the feel pass, and the owner's play-through of the exit test remain.
- **Watch for:** this milestone uses one DataModel. Keep server-side logic (spawning, respawning) and client-side logic (input, camera, rendering, the player's own character movement) in separate modules now, so M5 is a split and not a rewrite.

### M5: All roles in-process (L)

Slices. The game must still play after each one.

1. **Role interfaces.** Coordinator, launcher, data store, identity and transport as interfaces, each with a trivial in-process implementation, wired together only at startup. **Check:** M4 plays unchanged through them.
2. **Loopback transport.** An in-memory connection that still encodes and decodes every message. **Check:** messages round-trip as bytes; a test corrupts one and the receiver rejects it.
3. **Two DataModels.** A server and a client, each with its own Luau VM and DataModel, in one process. The server loads the place and handles spawning; the client renders, takes input and simulates its own character. **Check:** the two share no memory; the client starts with an empty tree.
4. **Replication, first version.** Instance creation, removal and property changes sent from server to client. **Check:** the client draws the Baseplate from replicated data alone.
5. **Character across the boundary.** The client simulates its own character and sends the result to the server (see [character ownership](project-overview.md#character-ownership)). The server spawns and respawns the character and hands its ownership to the client. **Check:** the game plays as in M4, and the server's copy of the character follows the client's through the transport.
6. **Join with a ticket.** The client asks the coordinator to join; the coordinator has the launcher start a server thread and returns an address and a signed, short-lived ticket; the server verifies it. **Check:** a join with a missing, expired or altered ticket is refused.
7. **Data store and identity.** SQLite behind the data store interface, a fixed local user behind the identity interface, and the game id in every key, registry entry and ticket. **Check:** a value written under one game id cannot be read under another, and survives a restart.
8. **Tier check guard.** A test that fails the build if code outside startup asks which tier it is in. **Check:** the exit test below.
- **Exit test:** the single-player exe plays exactly as in M4, but the client joined through the coordinator with a ticket, and everything the client shows arrived through serialised replication. A test fails if any code outside startup checks the tier.
- **Progress:** all eight slices are built and the exit test passes: the role interfaces, with the player starting through them; the loopback transport; a game server and a client with a tree, a Luau state and a physics world each, joined only by a loopback connection; and replication driven by the tree's journal of changes, with each client's own camera, each player's containers told to that player alone, and the default scripts on both sides and never sent. The character crosses the boundary: the client sends its movement as sequenced datagrams with its states and animation tracks, the server checks each movement against limits and can correct or move the character, and loose parts follow the server; [what is left](design/client-and-server.md#what-is-left-for-the-next-slices) is listed in the core design. A join carries a ticket the coordinator signs and the game server checks, the server runs on a thread of its own, and closing the window ends in a leave and the empty server stopping. The data store is a SQLite file. A test fails the build if code outside startup asks which tier it is in.

### M6: Split client and server (L)

Slices:

1. **Server executable.** A headless build with no renderer, for Linux and Windows, with the `place` command. **Check:** it loads the Baseplate and steps the simulation on both platforms with no client attached.
2. **QUIC transport.** The same messages as loopback, over `quinn`. **Check:** a Windows client joins a `place` server in another process on the same machine and plays.
3. **The `run` command.** Coordinator and launcher in one process, starting game servers as child processes. **Check:** the client is given only the coordinator's address, joins with a ticket, and a server process is started for it.
4. **Guest login.** The client makes a key pair on first run and proves it holds the key; the coordinator keeps the user id record with the key attached as one credential. **Check:** the same client gets the same user id after a restart; a different key gets a different one.
5. **Build id check.** **Check:** a client from a different build is refused with a clear message.
6. **Other players.** Characters replicated to every client, joining and leaving, and interpolation of remote characters. **Check:** two clients on one machine see each other walk, jump and leave.
7. **Across machines.** The server on Linux and the clients elsewhere, over a real network. **Check:** the exit test below.
- **Exit test:** a server on a Linux machine; two Windows clients on other machines join and see each other walk and jump. The Windows half of criterion 5. A mismatched build is refused.
- **Progress:** slices 1 to 6 are built; slice 7, across machines, and the exit test remain. The game server is its own crate with no renderer, building and stepping the Baseplate on Windows and on Linux. `placewright-server run` is a coordinator and a launcher in one process: it serves HTTPS with a certificate made from the game key, logs a guest in by a signed challenge, refuses a client of another build, starts each game server as a child process and stops it when empty. `placewright-player --join` is given only the coordinator's address and the game key, and joins the game server over QUIC with a ticket. Several clients on one server see each other join, walk, jump, die, respawn and leave. Of slice 7, the server builds and passes its tests on Linux, and two Windows clients have joined a server running in a Linux virtual machine on the same computer; the run on separate machines remains ([how to host](hosting.md)), and is made with the packaged client and server outputs once M10 is built; later milestones do not wait for it.

### M7: Browser client (L)

Slices:

1. **Client builds for WebAssembly.** The whole client, with Luau interpreted, loads in a page. **Check:** the page starts the client and shows an empty scene with no errors.
2. **Pack layout and HTTP fetching.** A pack laid out so pieces can be fetched on demand, and an asset loader that works the same from disk and from HTTP. **Check:** the browser client fetches the textures, sky and rig and draws a static Baseplate.
3. **WebTransport on the server.** The game server and coordinator accept browsers on the same endpoint as native clients. **Check:** the browser client completes a ticketed join.
4. **Guest key in the browser.** The key pair kept in browser storage. **Check:** reloading the page gives the same user id.
5. **Browser input.** Keyboard, mouse capture and resizing. **Check:** a browser player walks, jumps and turns the camera.
6. **Mixed session.** **Check:** the exit test below.
- **Exit test:** a browser player and a Windows player on the same server see each other move. Completes criterion 5.
- **Progress:** slice 1 is built: the client the windowed player uses is its own crate, and `scripts/build-web.sh` builds it into a WebAssembly module with a page; `scripts/check-web.sh` starts it in headless Chrome, where it draws an empty scene on WebGPU and runs Luau with no errors. Slice 2 is built: a [pack](packs.md) is an index and pieces named by their hashes, read the same from a folder, one file or HTTP; the windowed player gets its images and clips through the loader, and the page fetches a pack and draws a static Baseplate with its textures, sky and rig. Slice 3 is built: a game server accepts browsers over WebTransport on the same port as native clients, `run --web-root` serves the page and its pack beside the coordinator's API, and `scripts/browser-check.sh` has the page join a real server with a ticket and draw the Baseplate and its own character. Slices 4 to 6 are built: the page keeps its guest key in browser storage and is the same user after a reload, takes keyboard and mouse input with pointer lock, and in `scripts/browser-check.sh` a browser player and a Windows player on one server see each other walk and jump. All six slices are built and the exit test passes on one machine.
- **Note:** the pack format is fixed here, not in M8, because streaming is what constrains it.

### M8: Packager (M)

Slices:

1. **Command-line tool and project file.** Read the place file and a project file and report what was found. **Check:** it lists the Baseplate's contents, and rejects a bad project file with a clear message.
2. **Baking.** Scripts to Luau bytecode, the place to a binary snapshot, assets to engine formats, in the M7 pack layout. **Check:** the runtime plays from the baked pack exactly as from the raw file.
3. **Default asset replacement.** Each reference to a Roblox default is mapped to our original; anything unresolved is reported. **Check:** the pack holds no Roblox-owned content and the report is empty for the Baseplate.
4. **Client and server packs.** **Check:** a test confirms the server pack holds no textures or sounds and the client pack holds no server scripts.
5. **Single-player output.** A folder with the prebuilt runtime for Windows under the game's name and the pack beside it, the one for Linux with the pack attached, and a zip of it; or, where the project file asks, the pack attached into one exe, found through the exe's headers so that a signature added afterwards does not hide it. **Check:** each form plays on a machine with nothing else installed.
6. **Client and server outputs.** The client for Windows and Linux with its pack; the server executables for Linux and Windows with the server pack and a config file; the browser client's files; the build id stamped on all of them. **Check:** the outputs connect to each other, and refuse those of another build.
7. **Host and play output**, on the local network only. **Check:** a friend on the same network joins the single exe from another machine.
8. **Clean machine run.** **Check:** the exit test below.
- **Progress:** slices 1 to 7 are built. Slices 1 to 4: [`placewright.toml`](packager.md) is read and checked with errors that name the line, `placewright check` reports what a place holds, and `placewright build` bakes each place and its scripts to bytecode into a server pack, a client pack and a pack for both, with every Roblox default mapped to ours and nothing unresolved for the Baseplate; the runtime plays the built pack as it plays the raw file. The runtime's half of slice 5 and slice 7 are built: the player started with no arguments plays the pack beside its exe or attached to it, found through the exe's headers when a signature follows it; and `--host` lets one player's exe take in friends on the local network, who join with a code that pins the host's key. A friend on a second machine has not been tried. Slices 5 and 6 are built: `placewright build` writes the single-player folder and its zip, or one exe with the pack attached; the client output; the server output for Windows and Linux with its pack, `server.toml` and the game key; and the browser client's files, each stamped with a build id made from the runtime and the game's pack. `scripts/outputs-check.py` builds them from the Baseplate, has the client and the browser join the packaged server on Windows, and sees a client of another build refused; the Linux server is built in a Linux virtual machine and packaged runnable, but the packaged Linux server is not started by the check. Slice 8, the run on a clean machine, remains.
- **Exit test:** criterion 1. From the saved Baseplate file and a project file, one command produces the single-player exe, the client output and the server output, with no compiler installed. The server pack holds no textures; the client pack holds no server scripts.

### M9: Developer wizard (M)

A window for developers who would rather not write a project file by hand. It is a face on the packager, not a second packager: every answer it takes is a field of the project file, and Build runs the same code the command runs. The command stays for automated builds. It is drawn with `egui`.

Slices:

1. **Packager as a library.** The M8 command's work behind functions the wizard can call: read and check a project file, report what a place holds, build with progress reported step by step. **Check:** the command still passes M8's exit test through them.
2. **The window and its steps.** An `egui` window with back and next, holding a project in memory. **Check:** it opens, and a project file saved from it reads back the same.
3. **Places.** Pick the place files that make up the game, and choose the start place. **Check:** a file that is not a place is refused with the packager's own message.
4. **Outputs and hosting.** Choose the outputs (single-player exe, client and server, browser client) and the server setup (one machine or many), with only the choices the packager can build. **Check:** every combination offered builds.
5. **Game details.** Name, icon and where saves go. **Check:** the built exe carries the name and the icon.
6. **Build.** Run the build with a progress log, show any report from the packager, and open the output folder. **Check:** the exit test below.
7. **Open and edit.** Open a project file made by hand or by the wizard, change it and build again. **Check:** a field the wizard does not know is kept when it saves.
- **Progress:** all seven slices are built: [`placewright-wizard`](wizard.md) opens or starts a project, takes place files by dialog or by dropping them, refuses a file that is not a place with the packager's message, sets ids and the start place, and saves through the packager so a hand-made file keeps its comments and unknown fields. It offers only the outputs the packager can build, takes the game's name, icon and save folder, and builds on a thread of its own with a progress log, the packager's report and a button that opens the output folder; a built game exe carries the icon. Its screens are tested without a window, and a test drives it from a new project to a finished build whose files match the command's byte for byte. The exit test on a clean machine remains.
- **Exit test:** criterion 7. On a clean machine, with no command typed and no file edited by hand, a developer picks the saved Baseplate, answers the questions and gets the same outputs M8's command produces.

### M10: Many machines (M)

Slices. Slices 4 and 5 are independent of 1 to 3.

1. **The `coordinator` command.** The coordinator alone, with no launcher of its own. **Check:** it starts, accepts logins and reports that no machine can host yet.
2. **The `agent` command.** An agent joins a coordinator, proves it is allowed to, reports its capacity and starts game servers when asked. **Check:** a join starts a server on the agent's machine; an agent with the wrong secret is refused.
3. **Placement.** The coordinator picks a server with room, or an agent with capacity, and drops the servers of an agent that stops responding. **Check:** with a player limit of one, a second player is placed on a second server.
4. **Postgres.** Behind the data store interface. **Check:** the M5 data store tests pass unchanged against Postgres.
5. **Redis.** Behind the memory store and messaging interfaces. **Check:** a message published on one game server arrives on another.
6. **Two machines.** **Check:** the exit test below.
- **Progress:** slices 1 to 5 are built; slice 6, on two machines, remains. `placewright-server coordinator` is the coordinator alone, and `placewright-server agent` joins it from a host machine, proves itself with a shared secret that never crosses the network, and starts game servers when asked ([how to host](hosting.md)). The coordinator places a new server on the agent running the fewest, skips one that is full, and drops the servers of an agent it has not heard from; a test on one machine places players on two agents and stops one. [`placewright-netstore`](design/messaging-and-memory-store.md) holds a Postgres data store and user records that pass the same tests as the SQLite ones, and Redis behind the messaging and memory store interfaces, checked against real databases by `scripts/db-check.sh`. `--data-url` and `--users-url` choose Postgres for a server. The packager builds a coordinator's folder and a host's folder when the project file asks for it, the wizard offers the choice, and `scripts/outputs-check.py` runs the packaged coordinator with two packaged hosts on one machine. Scripts reach the data store, messaging and the memory store through [their services](design/store-services.md), and `--redis-url` chooses Redis for a server.
- **Exit test:** criterion 6. A coordinator on one machine, agents on two; each hosts a Baseplate server, and players are placed on both.

### Version 1 release

All seven criteria pass from packager output, not from development builds, on a clean machine. The Baseplate goes into the regression suite as rung 1.

## Beside version 1

### M11: Android (XL)

The single-player game and the client for Android, sold through Google Play or installed directly. It is not part of version 1. What it is, and what of it is decided, is in [Android](android.md).

Slices. Slice 6 needs nothing of Android and can run beside 2 to 5.

1. **Spike.** The player built for Android with the Baseplate packed in. **Check:** the character walks around on a real phone; frames a second and memory are written down.
2. **App lifecycle.** Saves, pausing, the screen lock, and the drawing made again. **Check:** leaving the app and coming back 20 times loses nothing.
3. **Phone behaviour.** Touch, fullscreen, landscape, notches, the Back button and the on-screen keyboard. **Check:** a fixture place is played from start to finish by touch.
4. **Packager.** A signed APK and AAB with the app id, build number and icon, and asset packs for a large game. **Check:** the APK is built with no Android tools and installs; Play's internal testing takes the AAB.
5. **Online client.** Joining, a change of network, coming back from the background, and Google Login by the account picker. **Check:** a phone and a computer play together, and one Google account is the same player on both.
6. **A payment provider for each platform.** The project file takes several, the server chooses for each player, and a provider may pay without a page. **Check:** with stand-in providers, each row of [the table](android.md#purchases) does as it says.
7. **Google Play Billing.** Buying, the server's check with Google, and purchases that are pending or cut short. **Check:** a test account buys a product and a pass, hosted and in single player, and each is given once.
8. **Wizard.** The Android outputs, the signing key, both providers and the warnings. **Check:** every combination of outputs and providers shows its warning and builds.
9. **Release.** The runtime in the release, CI, the command's reports, the notices and the documentation site. **Check:** a clean machine makes both Android outputs from a release.
10. **The rest.** Gamepads, the clipboard, Steam Login, and images in blocks that phones read. **Check:** each is tried on a real phone.
11. **Uploading to Google Play.** The wizard and the command upload a build to a testing track. **Check:** a new version reaches a phone through internal testing with no visit to the Play Console. **Proposed:** once Google has accepted a game's first public release, an update is uploaded to that too, after a clear confirmation.
12. **The store page.** The wizard fills in a privacy policy from what the game uses, and makes the store's pictures: the icon at Google's size, a banner with the game's name, and screenshots of the game. It sends them and the description to Google Play. **Check:** a game's store page is complete with no image editor, and only Google's questions are left to answer. **Proposed:** a hosted game's server shows its policy at a public address.
13. **Deleting an account.** A player deletes their account and what the game keeps of them, from the game's menu and from a page on the game's server, and the host does it in the admin panel. The policy, the answers for Google and the wizard say so. **Check:** a player of each way to log in is deleted from a running game, one who is playing among them, nothing of them is left but what the policy says, and a banned one who comes back is still banned.
- **Progress:** slices 1 to 8 and 10 to 13 are built: [an app made by a script](android.md#building-the-app) runs the Baseplate on a phone, walked by touch, and [its frames and memory](android.md#measured-on-a-phone) are written down. A game [stands still while its player is away](design/android-player.md#leaving-the-app-and-coming-back), fills the screen in landscape clear of a camera in it, and takes Back as Escape and [the keyboard on the screen](design/android-player.md#typing). Both are [checked on a phone](design/android-player.md#seen-on-a-phone), all but the screen lock and a call. [The packager makes the APK and the AAB](packager.md#the-outputs), and the single-player AAB installs from Google Play's internal testing and runs on a phone. Of slice 5, a phone and a computer [play together](design/android-player.md#seen-on-a-phone), a game goes on through [a change of network](design/android-player.md#a-change-of-network), and [Google's picker](android.md#google-logins-picker) opens and is cancelled; a Google account has not been picked, and QUIC has gone over Wi-Fi to a server on the internet, and not over mobile data. [Google Play Billing](design/google-play.md) is built on every side. Products and passes were bought on a phone in single player with Google's test cards, and each was given once; the hosted half of slice 7's check remains. [The wizard](wizard.md#android) makes the Android outputs and takes several providers; Google Play is among them. Of slice 9 the release is built: [a release holds the Android runtime](release.md#the-android-player), CI builds it, and the notices and the site have it. The workflows have not run on GitHub with it, and a clean machine has not tried it. The wizard leads through [everything Google needs](wizard.md#android) in a step of its own, with one key for the developer and another for the server. Slice 10 is built and [tried on a phone](design/android-player.md#seen-on-a-phone): a gamepad, by a stand-in; the clipboard; [emoji](design/text.md#emoji); [images in blocks that phones read](packs.md#the-blocks-of-a-phone); and Steam's page opening and the app coming back from it. A real gamepad and a login with a Steam account are left of its check. Slice 11 is built: [the wizard](wizard.md#uploading) and [the command](packager.md#uploading-to-google-play) upload to internal testing and update a public game. The command has released a build to internal testing with Google; that it reaches a phone remains of its check. Slice 12 is built: [the wizard](wizard.md#the-store-page) and [the command](packager.md#what-a-store-asks-for) make the page, its pictures and the privacy policy, and send the page. That was tried with the stand-in of Google alone, so its check remains. Slice 13 is built: [an account is deleted](design/account-deletion.md) from the menu, natively and in a browser, from `/delete-account` and from the admin panel, with its saved data, on every host. Its check was made with stand-ins for Steam and Google; a real account of theirs, and the menu on a phone, remain.
- **Exit test:** the wizard builds one game for every platform with both providers; it sells through PayPal on a computer and through Google Play on a phone.

### M12: Server admin panel (L)

A web page, behind a user name and a password, from which the person who hosts a game watches it and runs it. It is not part of version 1. What it is, and what of it is decided, is in [the admin panel](design/admin-panel.md).

Slices. Slices 4 to 7 need only 1 to 3, and can be built in any order.

1. **The door.** `admin set-password`, the panel's own port, the login and its guards, sessions, Admin access, and the record of what was done. **Check:** each guard has a test that fails without it; with no password set nothing listens.
2. **Asking a game server.** The control lines and the agents' orders both ways, and the reports. **Check:** a player is kicked from the coordinator, on its own machine and through an agent.
3. **Seeing and running.** Overview, Game servers, and who is playing now; kick, announce, start, drain and stop. **Check:** a drained server takes nobody more and stops once empty.
4. **Bans.** Kept with the user records, in SQLite and Postgres. **Check:** a banned player is refused with the words until the ban ends or is lifted, on every coordinator that shares the records.
5. **Log and performance.** The log's files and the week of samples. **Check:** a script's error on an agent's machine is found by its words; a day's chart survives a restart.
6. **Settings and restart.** **Check:** a saved field keeps the file's comments; a file the server cannot start with is undone by itself, and the panel says why.
7. **Saved data and purchases.** Finding a player's entries, edits, older versions, and the history of sales. **Check:** an edit never writes over a newer save; a product bought and given is in the history.
8. **Release.** The packager's `server.toml` and `README.txt`, hosting, and the documentation site. **Check:** the exit test below.
- **Progress:** slices 1 to 8 are built; the exit test remains.
- **Exit test:** on a public demo, with the panel opened over SSH and then through the proxy, every action of every screen is done once from a computer and once from a phone.

### M13 to M16: Project folders, dev runner, editor and plugins

A game kept as a folder of text files, run from its source while it is written, with an editor for its worlds that others can add to. They are not part of version 1, and are under way. The design, the slices and the exit tests are in [the editor and project folders](editor.md#roadmap).

## Tracks that run alongside

| Track | What | Needed by |
|---|---|---|
| **Original assets** | Baseplate texture, spawn decal, sky, the default rig, and walk, jump, fall and idle animations. All original work, none derived from Roblox assets | Grid texture and spawn decal by M4 slice 2; sky, sun and moon by M4 slice 3; rig and animations by M4 slice 8. See the [asset brief](asset-brief.md) |
| **Testing** | Headless tests from M3; the Baseplate as a permanent regression test; a loopback test that runs client and server in one process from M5; a browser test from M7 | Starts at M3 |
| **Legal and name** | Name checks, choosing the lawyer, the review | See [gates](#gates) |
| **Clean-room record** | A short note per subsystem of which public sources it was built from | Starts at M3 |
| **Docs** | The overview kept current; a doc per settled interface | Continuous |

The asset track is the one most likely to be forgotten and to block M4. The rig and its animations are made in this repo.

## Gates

No gate blocks any work. The [legal review](project-overview.md#legal-review) has not happened yet, and the public repo, outside contributions, M1 to M12 and the ladder do not wait for it.

## Owner decisions and when they are needed

| Decision | Currently | Needed before |
|---|---|---|
| Spelling of the name; which lawyer | Open | Legal review |
| The rungs of the place ladder | Proposed | Version 1 release |

When a decision is made, update the overview in the same change, as the repo rules require, and remove the row here.

## Risks

| Risk | Effect | Response |
|---|---|---|
| The terms restrict authoring in Studio for another runtime | Fewer developers can lawfully use it, and the pitch and our terms must change. Not fatal: a place file can be produced without Studio | Covered by the full legal review; no early answer needed. If it applies, build the version 1 Baseplate file without Studio |
| `mlua` does not build cleanly for WebAssembly | The browser client is blocked | M2 spike; fallback is binding Luau directly for that target |
| WebGPU or WebTransport is missing in a target browser | The browser client works in fewer browsers | Decide the supported browsers at M2; write down the fallback or accept the limit |
| M4 is built as one lump and M5 becomes a rewrite | Lost time | The module split noted in M4 |
| Character movement feels wrong | The Baseplate is unpleasant to play even though it passes | A feel pass at the end of M4; Rapier is revisited at rung 3 |
| Original rig and animations arrive late | M4 cannot finish | Start the asset track at M1 |
| Scope grows beyond the Baseplate | Version 1 never ships | Anything not on the M1 list waits for the ladder |
| The name does not clear | Renaming crates, docs and binaries: the crates carry the full name | Run the name checks now |

## After version 1

Each release is one rung of the [place ladder](project-overview.md#after-version-1-the-place-ladder). The rung's place joins the regression suite, and a release ships only when every earlier rung still runs.

| Release | Rung | Main new work | Note |
|---|---|---|---|
| 1.1 | 2 Baseplate with scripts | Developer scripts, remotes, the first public slice of the script API | Small; do it straight after version 1 |
| 1.2 | 3 Obstacle course | Many parts, moving platforms, touch events, tweens | The point to revisit Rapier |
| 1.3 | 4 Place with a HUD | The GUI system | Large; no library to reuse |
| 1.4 | 5 Saved progress | Datastores in real use, leaderboards | Account recovery becomes necessary here, because data is now worth losing |
| 1.5 | 6 Developer's own assets | Meshes, more image and sound types, custom animations | Finding, downloading and supplying assets is built |
| 1.6 | 7 Two places with a teleport | Place id map, teleports, reserved servers | |
| 1.7 | 8 Outdoor place | Terrain, particles, atmosphere | |
| 2.0 | 9 A real published game | An API usage audit drives the gaps | Needs a developer partner and their game |

The release numbers are placeholders. Rungs 3 to 8 can be reordered to suit the first real game that wants to move.

The platform tier (isolation, metering, accounts) stays off this roadmap until there is a game worth hosting, as the overview says.
