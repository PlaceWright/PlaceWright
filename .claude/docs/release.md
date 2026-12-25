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

`bash scripts/release.sh [--no-web | --web-from <folder>] [--linux] [--linux-server <file>] [--linux-player <file>]`, on Windows in Git Bash, writes under `<target>/release/dist`:

```text
PlaceWright-<version>-windows-x86_64/
    PlaceWright.exe
    placewright-cli.exe
    runtimes/            fill-runtimes.sh's folder: build, windows-x86_64/, web/, linux-x86_64/
    README.txt
PlaceWright-<version>-windows-x86_64.zip    that folder, under its name
PlaceWright-<version>-setup.exe              the installer, when Inno Setup is found
```

`<version>` is the workspace's version in `Cargo.toml`. The runtimes come from [`fill-runtimes.sh`](packager.md#the-runtimes), with `--web` unless `--no-web` or `--web-from` gives the browser client built elsewhere; `--linux` builds the Linux server and player in WSL, and `--linux-server` and `--linux-player` each take one built elsewhere from the same commit. All the release's programs link the C runtime in (`+crt-static`). A licence file, when the repo has one, is copied in beside the programs.

`python scripts/release-check.py [<folder>]` checks a laid-out folder as a developer would use it: `PlaceWright.exe` read by its headers alone, never started (the window subsystem, an icon, version information naming PlaceWright at the version), `placewright-cli.exe` a console program; then that folder's `placewright-cli --version`, `check` on the Baseplate, `check` and `build` of a single-player project with no `--runtimes`, and the game it made played hidden for 150 frames with a bare environment. It writes only under `<target>/release-check`.

## The installer

`installer/placewright.iss`, for [Inno Setup](https://jrsoftware.org/isinfo.php) 6, which the `windows-latest` runner has; `release.sh` compiles it with `ISCC` when it finds it. It installs for the user alone, with no administrator, to `%LOCALAPPDATA%\Programs\PlaceWright`, with a Start menu shortcut to `PlaceWright.exe`, the folder added to the user's `PATH` (a task, on by default) and an optional desktop shortcut; a new version replaces `runtimes` whole. The uninstaller, listed in Apps, removes the files, the shortcuts and the `PATH` entry. Its `AppId` stays the same in every version.

Inno Setup was chosen over WiX and NSIS as the one already on GitHub's Windows runner, with one script file and per-user installs built in.

## Signing

Signing is through [SignPath](https://signpath.io), whose foundation signs open-source projects for free, and is done only by the release workflow. It is off until the repository has the settings below, and a release made without them is unsigned, so Windows SmartScreen warns on the first run. **Proposed:** all of this section; it has not run, since the project has no SignPath account yet.

The workflow signs in two requests, each of which waits up to an hour for a person to approve it in SignPath:

1. The laid-out folder is uploaded as a GitHub artifact and signed with the artifact configuration `release-folder`. The signed files are copied back over the folder and `release.sh --package-only` makes the zip and the installer again from them.
2. The installer is uploaded and signed with the artifact configuration `installer`.

The player runtime is left unsigned: the packager changes it into each game's exe (icon, name, version), which would break a signature on it, so a developer signs their own game. The installer's uninstaller is not signed either; that needs Inno Setup's `SignTool`, which SignPath's GitHub action does not offer.

Settings on the GitHub repository:

| Kind | Name | Holds |
|---|---|---|
| Variable | `SIGNPATH_ORGANIZATION_ID` | The SignPath organisation's id; setting it turns signing on |
| Variable | `SIGNPATH_PROJECT_SLUG` | The SignPath project's slug |
| Variable | `SIGNPATH_SIGNING_POLICY_SLUG` | The signing policy, such as `release-signing` |
| Secret | `SIGNPATH_API_TOKEN` | An API token of a SignPath user who may submit to that policy |

In SignPath: add the predefined trusted build system "GitHub.com" to the organisation and link it to the project, install the [SignPath GitHub app](https://github.com/apps/signpath) on the repository, and give the project these two artifact configurations.

`release-folder`:

```xml
<artifact-configuration xmlns="http://signpath.io/artifact-configuration/v1">
  <zip-file>
    <pe-file path="PlaceWright.exe"><authenticode-sign/></pe-file>
    <pe-file path="placewright-cli.exe"><authenticode-sign/></pe-file>
    <directory path="runtimes/windows-x86_64">
      <pe-file path="placewright-server.exe"><authenticode-sign/></pe-file>
    </directory>
  </zip-file>
</artifact-configuration>
```

`installer`:

```xml
<artifact-configuration xmlns="http://signpath.io/artifact-configuration/v1">
  <zip-file>
    <pe-file path="PlaceWright-*-setup.exe"><authenticode-sign/></pe-file>
  </zip-file>
</artifact-configuration>
```

What the foundation asks of a project, from its [terms](https://signpath.org/terms): an open-source licence, a code signing policy on the project's page (it is in the [README](../../README.md#code-signing-policy)), multi-factor authentication for every team member on GitHub and SignPath, builds made by the automated workflow from this repository, and a person approving each release's signing.

## Continuous integration

`.github/workflows/ci.yml` runs `scripts/check.sh --ci` on every push, on `ubuntu-latest` and `windows-latest`. Neither runner has a graphics card. Windows draws in software with its own WARP adapter. The Linux job installs a virtual display (`xvfb`), the X libraries a window needs and Mesa's software Vulkan driver, lavapipe, as `LINUX_PACKAGES`, and runs the check under `xvfb-run`, so a hidden player opens its window there as it does anywhere.

`PLACEWRIGHT_REQUIRE_GRAPHICS`, set in CI, makes a test that finds no window or graphics adapter fail; without it such a test says `SKIPPED` and why.

To run what CI runs on one machine:

- **Linux**: `bash scripts/ci-linux.sh`, with Docker, builds an image as the runner is, from what `ci.yml` installs, and runs the check there on the working tree. A command after it is run in place of the check, such as `xvfb-run -a cargo nextest run --workspace --no-fail-fast`. The build is kept in the volume `placewright-ci`.
- **Windows with no graphics card**: `PLACEWRIGHT_SOFTWARE_GRAPHICS=1` has the tests that draw, and the players that tests start, use the software adapter.

`--ci` adds three steps to the check a developer runs:

- `cargo build --workspace`, which builds each program without the features its tests turn on. The tests build the programs they start themselves.
- The browser crates' WebAssembly build, which generates and links the code that the check otherwise only lints.
- `cargo test --doc`, as nextest runs no doc test. No doc test is written now.

`.config/nextest.toml` orders the tests for every run: the longest start first, so none runs on alone at the end, and those that draw or open a window run at most four at a time, since a loaded machine drops the frames they wait for.

A test of exact pixels allows for the least a software adapter may differ by, stated beside it.

## The workflow

`.github/workflows/release.yml` runs on a tag `v*` or by hand. A Linux job builds the Linux server, the Linux player and the browser client, with the headers the player needs as `LINUX_PACKAGES` and the WASI SDK and `wasm-bindgen` downloaded from their GitHub releases at pinned versions and checked against SHA-256 sums recorded from the first download; a Windows job takes them, runs `release.sh` with `--web-from`, `--linux-server` and `--linux-player`, and attaches the zip and the installer to a draft prerelease. Publishing the draft is left to the owner. It has not been run. It runs no tests: CI does.

## Open decisions

- **The SignPath account.** The owner applies at [signpath.org](https://signpath.org/apply) and sets the repository's variables and secret; until then releases are unsigned.
- **The version.** The workspace's version is `0.0.0`; a first release needs one, and tags `v<version>` to match.
