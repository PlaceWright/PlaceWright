#!/usr/bin/env bash
# Fills the packager's runtimes folder from release builds on this machine:
#   bash scripts/fill-runtimes.sh [--dist] [--linux] [--web] [--android]
#
# Writes <target>/release/runtimes, beside the release `placewright-cli`, which is where
# `placewright-cli build` looks for them (or give it --runtimes):
#   windows-x86_64/placewright-player.exe, placewright-server.exe   built here on Windows
#   linux-x86_64/placewright-player, placewright-server             with --linux, built in an
#                                    old system's image by linux-build.sh, so that they run
#                                    on old and new distributions; needs Docker. On Linux
#                                    without it, built here, for systems as new as this one
#   placewright-dev-player           beside the two built here: the player of `dev`, which has
#                                    the inspector, and which the packager puts in no game
#   web/                             with --web, the browser client's files (build-web.sh)
#   android/placewright-player.zip   with --android, the template of the Android player: the
#                                    app that android-build.sh makes, by android-template.py;
#                                    needs what android-tools.sh downloads
#   build                            the build id they are, which the packager checks
#   THIRD-PARTY-NOTICES.txt          the licences of what they are made with, which the
#                                    packager puts in each game (notices.py; needs Python 3)
#
# On Windows the C runtime is linked into each program (+crt-static), so a player needs
# no Visual C++ runtime installed. Release builds use their own settings, so this build
# shares nothing with the debug one.
#
# With --dist the player and the server are those of dist.sh: as fast as the compiler
# makes them, at many times the build time, as a release ships. The Linux ones of --linux
# and the Android one are then optimised as one program too, with no profile. DIST_ARGS
# holds options to hand to dist.sh.
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/commit.sh
target="${CARGO_TARGET_DIR:-target}"
out="$target/release/runtimes"

dist=0
linux=0
web=0
android=0
for arg in "$@"; do
    case "$arg" in
        --dist) dist=1 ;;
        --linux) linux=1 ;;
        --web) web=1 ;;
        --android) android=1 ;;
        *) echo "fill-runtimes: unknown option $arg" >&2; exit 2 ;;
    esac
done

case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*) here=windows ;;
    *) here=linux ;;
esac

if [[ "$here" == windows ]]; then
    export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="-C target-feature=+crt-static"
fi
built="$target/release"
if [[ "$dist" == 1 ]]; then
    # shellcheck disable=SC2086 # Options, parted by spaces.
    bash scripts/dist.sh ${DIST_ARGS:-}
    built="$target/dist-programs"
    cargo build --release -p placewright-cli -p placewright-inspect
else
    cargo build --release -p placewright-player -p placewright-server -p placewright-cli \
        -p placewright-inspect
fi
mkdir -p "$out"
rm -f "$out/THIRD-PARTY-NOTICES.txt"
python="$(command -v python3 || true)"
# On Windows `python3` can be a stub that only opens the store.
"${python:=python3}" -c '' 2>/dev/null || python=python
"$python" scripts/notices.py "$out/THIRD-PARTY-NOTICES.txt"
id="$("$target/release/placewright-cli" build-id)"
if [[ -f "$out/build" && "$(cat "$out/build")" != "$id" ]]; then
    # What was built elsewhere, or with an option not given now, is of another build,
    # and must not stay under this one's id. The packager says what is then missing.
    if [[ "$here" == windows ]]; then
        rm -rf "$out/linux-x86_64"
    else
        rm -rf "$out/windows-x86_64"
    fi
    rm -rf "$out/web" "$out/android"
fi
echo "$id" > "$out/build"

if [[ "$here" == windows ]]; then
    mkdir -p "$out/windows-x86_64"
    cp "$built/placewright-player.exe" "$built/placewright-server.exe" \
        "$target/release/placewright-dev-player.exe" "$out/windows-x86_64/"
else
    mkdir -p "$out/linux-x86_64"
    cp "$built/placewright-player" "$built/placewright-server" \
        "$target/release/placewright-dev-player" "$out/linux-x86_64/"
fi

if [[ "$linux" == 1 ]]; then
    profile=release
    [[ "$dist" == 1 ]] && profile=dist
    bash scripts/linux-build.sh programs "$profile" "$out/linux-x86_64"
    "$python" scripts/linux-needs.py "$out"/linux-x86_64/placewright-{player,server}
elif [[ "$here" == linux ]] &&
    ! "$python" scripts/linux-needs.py "$out"/linux-x86_64/placewright-{player,server} 2>/dev/null; then
    echo "fill-runtimes: the Linux programs run on systems as new as this one, and may not start" \
        "on older ones: give --linux to build them for those too" >&2
fi

if [[ "$web" == 1 ]]; then
    bash scripts/build-web.sh
    rm -rf "$out/web"
    cp -r "$target/web" "$out/web"
fi

if [[ "$android" == 1 ]]; then
    # It sets compilers for the app, which no other build here may have.
    (
        # It builds into target/, wherever the rest goes.
        profile=release
        [[ "$dist" == 1 ]] && profile=dist
        env -u CARGO_TARGET_DIR bash scripts/android-build.sh --profile "$profile"
        source scripts/android-env.sh
        mkdir -p "$out/android"
        "$python" scripts/android-template.py target/android/template.apk \
            "$out/android/placewright-player.zip" --aapt2 "$ANDROID_BUILD_TOOLS/aapt2"
    )
fi

echo "fill-runtimes: $out, build $(cat "$out/build")" >&2
find "$out" -maxdepth 2 -type f | sort >&2
