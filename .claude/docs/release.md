# Releasing PlaceWright

How PlaceWright itself is shipped to developers: the two programs, the release folder, its zip and installer, and the workflow that makes them on GitHub. What a developer does with it is on the [documentation site](#the-documentation-site).

**Proposed:** everything in this doc but the two programs and shipping both a zip and an installer.

## The two programs

| Program | Crate | What it is |
|---|---|---|
| `PlaceWright.exe` | `placewright-wizard` (its `[[bin]]` is `PlaceWright`) | The [wizard](wizard.md). A window program in release, so opening it opens no console |
| `placewright-cli.exe` | `placewright-cli` | The [command](packager.md#the-commands), a console program |

Windows makes a program choose between a window and a console, so a release has one of each. Windows file names ignore case, so the command is not `placewright.exe`, which `PlaceWright.exe` would clash with. Both find the runtimes in `runtimes` beside them (`Runtimes::beside_this_program`).

The mark on both is `crates/wizard/icon/placewright.png`, 256 pixels, drawn from the three shapes of `branding/placewright.svg`. The wizard shows it as its window's icon; `scripts/release.sh` puts it on both exes as their icon, with version information naming each at the workspace's version, through `crates/wizard/examples/stamp.rs`, which calls the packager's own `icon::set_exe_icon` and `version::set_exe_version`, as the packager does a game's exes.

## The release folder

`bash scripts/release.sh [--no-web | --web-from <folder>] [--linux] [--linux-server <file>] [--linux-player <file>] [--android | --android-player <file> [--android-symbols <file>]]`, on Windows in Git Bash, writes under `<target>/release/dist`. `--folder-only` stops at the folder, and `--package-only` packages the one that is there, after adding what it is given:

```text
PlaceWright-<version>-windows-x86_64/
    PlaceWright.exe
    placewright-cli.exe
    placewright-vscode.vsix   the VS Code extension, by scripts/vscode.sh
    runtimes/            fill-runtimes.sh's folder: build, windows-x86_64/, web/, linux-x86_64/,
                         android/placewright-player.zip
    README.txt, LICENSE-MIT, LICENSE-APACHE
    THIRD-PARTY-NOTICES.txt
PlaceWright-<version>-windows-x86_64.zip    that folder, under its name
PlaceWright-<version>-setup.exe              the installer, when Inno Setup is found
PlaceWright-<version>-android-symbols.zip    what an Android crash is read with
```

`<version>` is the workspace's version in `Cargo.toml`. The [VS Code extension](design/vscode.md#building-it) needs Node with npm. The runtimes come from [`fill-runtimes.sh --dist`](packager.md#the-runtimes), with `--web` unless `--no-web` or `--web-from` gives the browser client built elsewhere; `--linux` builds the Linux server and player [in a container](#which-linux-systems), and `--linux-server` and `--linux-player` each take one built elsewhere from the same commit. `--android` and `--android-player` do the same for [the Android player](#the-android-player). All the release's programs link the C runtime in (`+crt-static`).

`python scripts/release-check.py [<folder>]` checks a laid-out folder as a developer would use it: `PlaceWright.exe` read by its headers alone, never started (the window subsystem, an icon, version information naming PlaceWright at the version), `placewright-cli.exe` a console program, the VS Code extension whole and of that version; then that folder's `placewright-cli --version`, `check` on the Baseplate, `check` and `build` of a single-player project with no `--runtimes`, and the game it made played hidden for 150 frames with a bare environment. With the Android player in the release, the project is built for Android too, and each APK and bundle is checked as far as no Android tool is needed: its files, its signatures, and a library that is stripped and lies where a phone can map it. `python scripts/android-check.py --outputs <target>/release-check/out/android` has Google's tools check them. It writes only under `<target>/release-check`.

## The notices

`python scripts/notices.py <file>` writes `THIRD-PARTY-NOTICES.txt`: PlaceWright's own licence, then those of every crate `Cargo.lock` has for the shipped programs on Windows, on Linux, on Android and in the browser, of Rust's own library, of the C and C++ libraries linked in, and of the fonts. Each text is there once, with all it is the licence of. `fill-runtimes.sh` puts it in the runtimes folder, `release.sh` copies it beside the programs too, and the packager puts it [in every output](packager.md#the-outputs), since a game holds our programs and so all that is in them.

A crate's licence is read from its source. One that ships none has its text in `installer/licences`, from its project's repository, and a line in the script; a crate with neither stops the release. What is linked in and is no crate is listed in the script's `OTHERS` by hand, so a new C library there, or a new Rust version's `rust-library.txt`, is for whoever adds it.

## The programs a game ships with

`bash scripts/dist.sh` builds `placewright-player` and `placewright-server` as fast as the compiler makes them, in `<target>/dist-programs`; `release.sh` ships those. `cargo build --release` stays the quick build, and a speed worth writing down is measured on these. The `dist` profile in `Cargo.toml` is `release` with the whole program optimised as one (`lto = "fat"`, `codegen-units = 1`).

They are built twice, to be made for what runs most. The first build counts what it runs while `scripts/train.py` plays the fixture places with it, a client joined to a server among them, with the scripts and input in `scripts/training/`; `llvm-profdata` puts the counts together, and the second build reads them.

- It needs `llvm-profdata` (`rustup component add llvm-tools`), Python 3, and somewhere to draw; `--gpu software` draws with no graphics card. Where one is missing or the play fails, it says `NO PROFILE` and why, and builds once without, or stops if given `--need-profile`. `--no-profile` asks for that; `--profile <file>` takes the counts of an earlier run from the same source.
- Both builds must have the same settings and the same packages. A function's name holds a hash of them, and counts under another name are passed over in silence; what was never counted is built small and slow. So what a game does and no fixture place does is worth adding to `train.py`.
- Only places in `fixtures/places/` are played, so the build is the same for everyone.
- The browser client is built apart, for its size, and the Linux programs that `fill-runtimes.sh --linux` builds have no profile; those of a tagged release do.
- `panic` stays `unwind` in every profile. The player catches a panic to end a run with its words, as do the renderer's work on other threads, the image reader and the script engine, and Lua errors unwind through Rust.

What each is worth, as the player's own work for a frame in the constraints place, which is among those played (medians of 6 runs of 3000 frames): `release` 1.69 ms, the whole program as one 1.56, and with the counts 1.43. The two builds take 17 and 11 minutes on a busy machine of 16 cores, against 3 for the player with `release`.

**Proposed**, none of it on:

- **Newer processors only** (`-C target-cpu=x86-64-v3`): no gain that shows, and a processor without AVX2 could not start the game.
- **clang for the C and C++ code**, with or without optimising it as one with the Rust: no gain that shows over the whole program as one, and one more tool to install.
- **mimalloc committing pages as they are used** (`MIMALLOC_PAGE_COMMIT_ON_DEMAND=1` tries it with no build): 0.2 to 0.7 GB less memory held in a large world, for perhaps 5% more work a frame. Its other settings gained nothing: `PURGE_DELAY=0` holds about as much, and `ARENA_EAGER_COMMIT=1` holds 2 GB more.

### The Android player

A release holds the template that every game's Android outputs are made from, `runtimes/android/placewright-player.zip`, [built](android.md#building-the-app) by `fill-runtimes.sh --android`, and with `--dist` with the `dist` profile. It adds 42 MB to the release, and the symbols are 48 MB. The build takes some 10 minutes on four processors and 8 GB of memory. What the profile gains in frames on a phone is not measured. The installer takes it in with the rest of the folder.

- **It is not signed.** Each game's own key signs what the packager makes of it, as the Windows player is left for the game's developer to sign.
- **Its symbols are apart**, in `PlaceWright-<version>-android-symbols.zip` beside the release, and not among its downloads: see [reading a crash](android.md#reading-a-crash). An [upload to Google Play](design/google-play.md#uploading-the-game) looks for a file whose name ends in `symbols.zip` in `runtimes/android`, in the release's folder and beside it, and in the `android` folders there. An installed PlaceWright has none.
- **It has no profile of what runs most.** The counts would have to be made on a phone: a counting build played there by `train.py`'s places over `adb`, its counts fetched from the app's folder, and the second build made from them. Counts fit only the source they were made from and no runner has a phone, so each release would need a person with one.

### Which Linux systems

The Linux programs run on 64-bit x86 systems with glibc 2.28 or newer: Ubuntu 20.04, Debian 10, RHEL, Rocky and AlmaLinux 8, and all that came after. A Linux program asks for the C library of the system it was linked on, or a newer one, and does not start where it is older, so what they are linked on decides it and nothing in our code does.

`scripts/linux-build.sh` therefore compiles in a container: an image of AlmaLinux 8 with a new GCC, `manylinux_2_28`, which the Python packagers keep up for this purpose. It needs Docker. `programs <profile> <folder>` builds the working tree on Windows or Linux, for `fill-runtimes.sh --linux`; `cargo ...` runs this machine's own cargo in the image, for `dist.sh --old-systems`, which plays with the first build outside it.

- `python scripts/linux-needs.py <program>...` reads what a program asks of a system, and fails on a newer C or C++ library or on any library that a system may be without. The server needs only the C and C++ libraries; the player also `libasound.so.2` and `libudev.so.1`, which a desktop has.
- `bash scripts/linux-try.sh <folder>` starts both on each distribution, old and new, in containers: the server until its game server is ready, the player for its usage alone, as a container has no display.
- The release workflow runs both, so a release that would not start on one of them is not made.

**Proposed:** AlmaLinux 8 as the oldest, over a glibc linked in (musl), with which the player could not load a system's graphics drivers, and over Ubuntu 22.04, which leaves out RHEL 9 and Debian 11.

## The demos

Two fixture places are played in public, [Baseplate](https://baseplate.placewright.dev/) and [Car Driving](https://car.placewright.dev/), and the [README](../../README.md) and the documentation site's `demos.md` link to them and to their downloads. Each is built with all four outputs, and its client and single-player zips are the files of the GitHub release `demos`, a pre-release so that it is never the latest. No place, zip or key of theirs is in the repository.

A client joins only a server of its own build, so the servers and the files of `demos` are always replaced together. A build that is handed out keeps its game key: with a new one, players need a new client. `<Game>-server.zip` is never uploaded, as it holds that key.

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

`.github/workflows/ci.yml` runs `scripts/check.sh --ci` on every push, on `ubuntu-latest` and `windows-latest`. Neither runner has a graphics card. Windows draws in software with its own WARP adapter. The Linux job installs a virtual display (`xvfb`), the X libraries a window needs and Mesa's software Vulkan driver, lavapipe, as `LINUX_PACKAGES`, and runs the check under `xvfb-run`, so a hidden player opens its window there as it does anywhere. The display is started with `-noreset`: without it, it starts afresh whenever its last window closes, and refuses a player that starts just then.

`PLACEWRIGHT_REQUIRE_GRAPHICS`, set in CI, makes a test that finds no window or graphics adapter fail; without it such a test says `SKIPPED` and why.

A job of its own, `android`, runs `scripts/check-android.sh --app` on `ubuntu-latest` beside those two: it [lints the Android player, builds its app and has Google's tools check an APK and a bundle](android.md#building-the-app) of it, with the quick profile. It takes some 9 minutes on four processors, at the same time as the others. The runner's image has the SDK, NDK and JDK at our versions; `scripts/android-tools.sh` downloads what it may come to lack, each checked against its SHA-256.

To run what CI runs on one machine:

- **Linux**: `bash scripts/ci-linux.sh`, with Docker, builds an image as the runner is, from what `ci.yml` installs, and runs the check there on the working tree. A command after it is run in place of the check, such as `xvfb-run -a cargo nextest run --workspace --no-fail-fast`. The build is kept in the volume `placewright-ci`; two checkouts running it at once each need a volume of their own, by `VOLUME=<name>`. `--android` runs the Android job instead; its first run downloads Google's SDK and NDK, under [Google's licence](https://developer.android.com/studio/terms).
- **Windows with no graphics card**: `PLACEWRIGHT_SOFTWARE_GRAPHICS=1` has the tests that draw, and the players that tests start, use the software adapter.

`--ci` runs every test though one fails, and adds three steps to the check a developer runs:

- `cargo build --workspace`, which builds each program without the features its tests turn on. The tests build the programs they start themselves.
- The browser crates' WebAssembly build, which generates and links the code that the check otherwise only lints.
- `cargo test --doc`, as nextest runs no doc test. No doc test is written now.

`.config/nextest.toml` orders the tests for every run: the longest start first, so none runs on alone at the end, and those that draw or open a window run at most four at a time, since a loaded machine drops the frames they wait for.

`REQUIRE_NODE`, set in CI, makes a missing Node fail the check, which else skips the tests of the purchase relay and of [the VS Code extension](design/vscode.md#building-it).

A test of exact pixels allows for the least a software adapter may differ by, stated beside it.

## The workflow

`.github/workflows/release.yml` makes the release on GitHub's machines, in two to four hours: the way to a signed one, and for when [this machine](#a-release-on-this-machine) cannot. It runs by hand alone; pushing a tag does not start it. It has five jobs. The first checks the version. Three then build at the same time: a Linux job builds the browser client, and the Linux server and player with [`dist.sh --old-systems`](#the-programs-a-game-ships-with) under `xvfb-run`, checked for [the systems they run on](#which-linux-systems), with what the player needs to build and to draw in software as `LINUX_PACKAGES` and the WASI SDK and `wasm-bindgen` downloaded from their GitHub releases at pinned versions and checked against SHA-256 sums recorded from the first download; an Android job, on Linux, builds [the Android player's template](#the-android-player) and its symbols; a Windows job runs `release.sh --folder-only --no-web`, which plays its places in software too. The last job adds what the others built to the folder with `release.sh --package-only`, `--web-from`, `--linux-server`, `--linux-player`, `--android-player` and `--android-symbols`, signs, and attaches the zip, the installer and the symbols to a draft prerelease. Publishing the draft is left to the owner. It runs no tests: CI does.

A run on a tag, `gh workflow run release.yml --ref v<version>`, builds the programs [twice](#the-programs-a-game-ships-with), for what runs most, and stops if that fails. A trial by hand builds them once, which is much faster and makes slower programs; its `profile` input, `gh workflow run release.yml -f profile=true`, has it build as a tag does, and is worth a run before a tag when `dist.sh`, `train.py` or the workflow has changed. Push no change to a workflow while a trial runs: GitHub then refuses it the draft, with a 403, as its commit's workflows are not `main`'s.

The first job runs `scripts/release-notes.py`, which fails unless the tag is `v` and the version in `Cargo.toml`, and [the release notes](../../docs/src/release-notes.md) have a section for it. That section is the draft's text.

## A release on this machine

`bash scripts/release-local.sh [--publish] [<commit>]`, on Windows in Git Bash, does what the workflow does but sign: the same scripts, with the parts (Windows, the wizard and the command, Linux, the browser client, Android) built at the same time. It builds a commit, `HEAD` unless told, in the worktree `.claude/worktrees/release`, never the files being worked on, and without the shared compile cache. The Linux programs are built twice in the old system's image and played in between in one of Ubuntu, by `linux-build.sh trained`, as the old system's software Vulkan driver does not start. They are as fast as the workflow's; the Windows ones are played on this machine's graphics card. It tries the programs with `linux-try.sh` and `release-check.py`. From empty build folders it takes 36 minutes on 64 cores, 30 of them the two Windows builds, whose last step runs on one.

Without `--publish` nothing leaves the machine. With it, the script first makes sure that the commit is on GitHub's `main`, that CI passed for it and that the tag is new; after the build it tags the commit, pushes the tag and uploads the files to a draft prerelease. Publishing the draft is left to the owner.

To release: set the version in `Cargo.toml`, run any cargo command so that `Cargo.lock` follows, write the version's section in the release notes, push, and run it with `--publish` once CI passes.

## The documentation site

`docs/` is the site for developers who use PlaceWright, at `https://placewright.dev/`: how to install it, make a game, host it, and what works. It is made with [mdBook](https://rust-lang.github.io/mdBook/); `mdbook serve docs` shows it on this machine. `.github/workflows/docs.yml` builds it on a change to `docs/` and puts it on GitHub Pages from `main`, for which the repository's Pages settings must have GitHub Actions as their source. mdBook was chosen as one program with nothing else to install, over plain Markdown. Its look is ours: `docs/theme/` holds the bar across the top, the colours for light and dark, which are the wizard's, the fonts and the names on the links between pages, all over mdBook's own style sheets and with no copy of its page template, so a new mdBook is taken by its version alone.

Its readers are developers, who test their own game before they release it. So a page says what a feature does and where to test it, such as PayPal's sandbox or Google Play's internal testing, and not that it is "not ready" or "not tried". What our own tests do not cover with the real service is stated once, under **Before you release** in `what-works.md`, and the other pages link there. Keep that paragraph true as it is narrowed. A real limit, such as a feature that is not built, is still said plainly where it matters.

The workflow also puts [the admin panel's demo](design/admin-panel.md#the-demo) at `/admin-demo/`, and runs on a change to that. mdBook does not know of it, so pages link to it by its whole address.

Its pictures are made with no window. `wizard-outputs.png` is `5-outputs-chosen.png` of the [wizard's tests](wizard.md), with the 8 pixels round the window cut off. `admin-overview.png` and `admin-players.png` are the panel in headless Chrome, 1200 and 1360 pixels wide, on a test game with made-up players as in `crates/server/tests/admin/running.rs`; draw them again when those screens change.

The README is a short description and a quick start, and what is longer goes on the site. A change to what a developer sees, such as a field of the project file, a step of the wizard or a flag of the server, changes the site in the same commit. The design of the engine stays in `.claude/docs/`.

## Open decisions

- **The SignPath account.** The owner applies at [signpath.org](https://signpath.org/apply) and sets the repository's variables and secret; until then releases are unsigned.
