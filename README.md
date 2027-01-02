# PlaceWright

**A Roblox-compatible game engine.**

PlaceWright loads your place files (`.rbxl` or `.rbxlx`, saved from Studio or built with Rojo) and runs their Luau scripts unchanged on an engine of its own, written in Rust. What comes out is a standalone game that you own and host: a single-player game for Windows, Linux and Android, or a client for players with a server you run on your own machines, and a browser client that the server gives out.

**[Documentation](https://placewright.dev/)** · **[Try a demo](#try-it)** · [Download](https://github.com/PlaceWright/PlaceWright/releases) · [What works](https://placewright.dev/what-works.html) · [Discord](https://discord.gg/bHky4EwvVD)

Not affiliated with Roblox Corporation.

> PlaceWright is in active development, and things can change between versions. [Test your game](https://placewright.dev/what-works.html#before-you-release) on each new version before you hand it out.

## Try it

| Game | In your browser | Multiplayer client | Single-player |
|---|---|---|---|
| **Car Driving** | [Play](https://car.placewright.dev/) | [Windows and Linux](https://github.com/PlaceWright/PlaceWright/releases/download/demos/Car-Driving-PlaceWright-Demo-client.zip) | [Windows](https://github.com/PlaceWright/PlaceWright/releases/download/demos/Car-Driving-PlaceWright-Demo-single-player-windows.zip) · [Linux](https://github.com/PlaceWright/PlaceWright/releases/download/demos/Car-Driving-PlaceWright-Demo-single-player-linux.zip) |
| **Baseplate** | [Play](https://baseplate.placewright.dev/) | [Windows and Linux](https://github.com/PlaceWright/PlaceWright/releases/download/demos/Baseplate-PlaceWright-Demo-client.zip) | [Windows](https://github.com/PlaceWright/PlaceWright/releases/download/demos/Baseplate-PlaceWright-Demo-single-player-windows.zip) · [Linux](https://github.com/PlaceWright/PlaceWright/releases/download/demos/Baseplate-PlaceWright-Demo-single-player-linux.zip) |

The browser and the client join the same server, so you can play together. Choose **Play as guest** to try one without an account.

- The browser needs WebGPU. Chrome is the one we test with and recommend.
- To play a download, unzip it and open the `.exe`. On Linux, start the file ending in `-linux`. The builds are not signed yet, so if Windows says it protected your PC, choose **More info**, then **Run anyway**.
- An email account works for that one game. No email is ever sent, so a forgotten password cannot be reset: use one you use nowhere else.

## Quick start

1. Download the installer from [Releases](https://github.com/PlaceWright/PlaceWright/releases) and run it. It needs 64-bit Windows 10 or 11. The builds are not signed yet, so if Windows says it protected your PC, choose **More info**, then **Run anyway**.
2. Open **PlaceWright** from the Start menu and start a new project.
3. Add your place file, and press **Next** until **Build**.
4. Open the output folder. Your game is in `single-player`, with a zip to give to players.

![The wizard's Outputs step](docs/src/images/wizard-outputs.png)

From a terminal, `placewright-cli build placewright.toml` [does the same](https://placewright.dev/command-line.html). To let players join each other, see [Hosting a server](https://placewright.dev/hosting.html).

## Building from source

With [Rust](https://rustup.rs), Git and, on Windows, the Visual Studio C++ build tools:

```sh
cargo run -p placewright-wizard              # the wizard
cargo run -p placewright-editor              # the editor, at its beginning: it looks and changes nothing
cargo run -p placewright-cli -- help         # the command
```

[Building from source](https://placewright.dev/building.html) has the rest. Contributions are welcome: [Contributing](https://placewright.dev/contributing.html) has how to set up your system and send a change.

## Licence

PlaceWright is licensed under either of the [Apache License, Version 2.0](LICENSE-APACHE) or the [MIT license](LICENSE-MIT), at your option. You may ship the games you build with it on any terms you like; pass on the `THIRD-PARTY-NOTICES.txt` that each build puts beside them. Unless you say otherwise, anything you contribute is licensed the same way.

It is written only from public documentation, the public API dump, observed behaviour and the reflection database bundled with `rbx-dom`, and holds no Roblox code or assets.

## Code signing policy

The builds are not signed yet. Once they are: free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- **Committers and reviewers:** the [members](https://github.com/orgs/PlaceWright/people) of the PlaceWright organisation on GitHub.
- **Approvers:** its [owners](https://github.com/orgs/PlaceWright/people?query=role%3Aowner).
- Every signed release is built by the [release workflow](.github/workflows/release.yml) on GitHub's own runners from a tagged commit of this repository, and each signing is approved by a person.

**Privacy policy:** This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it. [What PlaceWright sends](https://placewright.dev/licence.html#what-placewright-sends) lists what it and the games made with it reach, and when.
