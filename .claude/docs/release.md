# Releasing PlaceWright

How PlaceWright itself is shipped to developers: the two programs, the release folder, its zip and installer, and the workflow that makes them on GitHub. What a developer does with it is in the [README](../../README.md).

**Proposed:** everything in this doc but the two programs and shipping both a zip and an installer.

## The two programs

| Program | Crate | What it is |
|---|---|---|
| `PlaceWright.exe` | `placewright-wizard` (its `[[bin]]` is `PlaceWright`) | The [wizard](wizard.md). A window program in release, so opening it opens no console |
| `placewright-cli.exe` | `placewright-cli` | The [command](packager.md#the-commands), a console program |

Windows makes a program choose between a window and a console, so a release has one of each. Windows file names ignore case, so the command is not `placewright.exe`, which `PlaceWright.exe` would clash with. Both find the runtimes in `runtimes` beside them (`Runtimes::beside_this_program`).

The mark on both is `crates/wizard/icon/placewright.png`, 256 pixels, drawn from the three shapes of `branding/placewright.svg`. The wizard shows it as its window's icon; `scripts/release.sh` puts it on both exes as their icon, with version information naming each at the workspace's version, through `crates/wizard/examples/stamp.rs`, which calls the packager's own `icon::set_exe_icon` and `version::set_exe_version`, as the packager does a game's exes.

## The release folder

`bash scripts/release.sh [--no-web] [--linux | --linux-server <file>] [--web-from <folder>]`, on Windows in Git Bash, writes under `<target>/release/dist`:

```text
PlaceWright-<version>-windows-x86_64/
    PlaceWright.exe
    placewright-cli.exe
    runtimes/            fill-runtimes.sh's folder: build, windows-x86_64/, web/, linux-x86_64/
    README.txt
PlaceWright-<version>-windows-x86_64.zip    that folder, under its name
PlaceWright-<version>-setup.exe              the installer, when Inno Setup is found
```

`<version>` is the workspace's version in `Cargo.toml`. The runtimes come from [`fill-runtimes.sh`](packager.md#the-runtimes), with `--web` unless `--no-web` or `--web-from` gives the browser client built elsewhere; `--linux` builds the Linux server in WSL, and `--linux-server` takes one built elsewhere from the same commit. All the release's programs link the C runtime in (`+crt-static`). A licence file, when the repo has one, is copied in beside the programs.

`python scripts/release-check.py [<folder>]` checks a laid-out folder as a developer would use it: `PlaceWright.exe` read by its headers alone, never started (the window subsystem, an icon, version information naming PlaceWright at the version), `placewright-cli.exe` a console program; then that folder's `placewright-cli --version`, `check` on the Baseplate, `check` and `build` of a single-player project with no `--runtimes`, and the game it made played hidden for 150 frames with a bare environment. It writes only under `<target>/release-check`.

## The installer

`installer/placewright.iss`, for [Inno Setup](https://jrsoftware.org/isinfo.php) 6, which the `windows-latest` runner has; `release.sh` compiles it with `ISCC` when it finds it. It installs for the user alone, with no administrator, to `%LOCALAPPDATA%\Programs\PlaceWright`, with a Start menu shortcut to `PlaceWright.exe`, the folder added to the user's `PATH` (a task, on by default) and an optional desktop shortcut; a new version replaces `runtimes` whole. The uninstaller, listed in Apps, removes the files, the shortcuts and the `PATH` entry. Its `AppId` stays the same in every version.

Inno Setup was chosen over WiX and NSIS as the one already on GitHub's Windows runner, with one script file and per-user installs built in.

## Signing

Nothing is signed, so Windows SmartScreen warns on the first run. Signing would go in `release.sh` after the exes are stamped (a signature does not survive the stamp), then on the installer through Inno Setup's `SignTool`; the certificate would come from a secret of the workflow, never the repo.

## The workflow

`.github/workflows/release.yml` runs on a tag `v*` or by hand. A Linux job builds the Linux server and the browser client, with the WASI SDK and `wasm-bindgen` downloaded from their GitHub releases at pinned versions and checked against SHA-256 sums recorded from the first download; a Windows job takes them, runs `release.sh` with `--web-from` and `--linux-server`, and attaches the zip and the installer to a draft prerelease. Publishing the draft is left to the owner. It has not been run.

## Open decisions

- **The licence.** The repo has none, so the release carries none.
- **Signing**, and with what certificate.
- **The version.** The workspace's version is `0.0.0`; a first release needs one, and tags `v<version>` to match.
