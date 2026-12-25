#!/usr/bin/env bash
# Fills the packager's runtimes folder from release builds on this machine:
#   bash scripts/fill-runtimes.sh [--linux] [--web]
#
# Writes <target>/release/runtimes, beside the release `placewright-cli`, which is where
# `placewright-cli build` looks for them (or give it --runtimes):
#   windows-x86_64/placewright-player.exe, placewright-server.exe   built here on Windows
#   linux-x86_64/placewright-player, placewright-server             built here on Linux;
#                                    on Windows, --linux builds them in WSL
#   web/                             with --web, the browser client's files (build-web.sh)
#   build                            the build id they are, which the packager checks
#
# On Windows the C runtime is linked into each program (+crt-static), so a player needs
# no Visual C++ runtime installed. Release builds use their own settings, so this build
# shares nothing with the debug one.
#
# --linux from Windows builds in WSL, on the distribution's own disk, offline, as
# .claude/docs/hosting.md describes: PLACEWRIGHT_WSL_DIR (default ~/placewright-linux)
# holds the toolchain in rust/, the vendored crates in vendor/, the source in src/, and
# .cargo/config.toml beside them, which points at vendor/. The working tree's files are copied into
# src/ first. Without that folder, the Linux runtimes are left out and the packager says so.
# The player also needs the ALSA and udev headers there (libasound2-dev, libudev-dev); if
# it does not build, the server is kept and the player alone is left out.
set -euo pipefail
cd "$(dirname "$0")/.."
target="${CARGO_TARGET_DIR:-target}"
out="$target/release/runtimes"

linux=0
web=0
for arg in "$@"; do
    case "$arg" in
        --linux) linux=1 ;;
        --web) web=1 ;;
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
cargo build --release -p placewright-player -p placewright-server -p placewright-cli
mkdir -p "$out"
"$target/release/placewright-cli" build-id > "$out/build"

if [[ "$here" == windows ]]; then
    mkdir -p "$out/windows-x86_64"
    cp "$target/release/placewright-player.exe" "$target/release/placewright-server.exe" \
        "$out/windows-x86_64/"
else
    mkdir -p "$out/linux-x86_64"
    cp "$target/release/placewright-player" "$target/release/placewright-server" "$out/linux-x86_64/"
fi

if [[ "$linux" == 1 && "$here" == windows ]]; then
    wsl_dir="${PLACEWRIGHT_WSL_DIR:-~/placewright-linux}"
    if wsl.exe -e bash -c "test -d $wsl_dir/src && test -d $wsl_dir/vendor"; then
        echo "fill-runtimes: building the Linux runtimes in WSL, in $wsl_dir" >&2
        git ls-files -z --cached --others --exclude-standard \
            | tar --null -T - -cf - \
            | wsl.exe -e bash -c "cd $wsl_dir/src && tar -xf -"
        wsl.exe -e bash -lc "cd $wsl_dir/src && PATH=$wsl_dir/rust/bin:\$PATH \
            cargo build --release --offline -p placewright-server --target-dir $wsl_dir/target"
        mkdir -p "$out/linux-x86_64"
        wsl.exe -e bash -c "cat $wsl_dir/target/release/placewright-server" \
            > "$out/linux-x86_64/placewright-server"
        built="$(wsl.exe -e bash -c "$wsl_dir/target/release/placewright-server --version" | tr -d '\r')"
        echo "fill-runtimes: $built for Linux" >&2

        # The player: one of an earlier build must not stay if this one does not build.
        rm -f "$out/linux-x86_64/placewright-player"
        left_out=""
        if ! wsl.exe -e bash -c "test -f /usr/include/alsa/asoundlib.h"; then
            left_out="the ALSA headers are not installed in WSL (libasound2-dev)"
        elif ! wsl.exe -e bash -c "test -f /usr/include/libudev.h"; then
            left_out="the udev headers are not installed in WSL (libudev-dev)"
        elif ! wsl.exe -e bash -lc "cd $wsl_dir/src && PATH=$wsl_dir/rust/bin:\$PATH \
            cargo build --release --offline -p placewright-player --target-dir $wsl_dir/target"; then
            left_out="it did not build in WSL; cargo's error is above"
        elif ! wsl.exe -e bash -c "cat $wsl_dir/target/release/placewright-player" \
            > "$out/linux-x86_64/placewright-player"; then
            rm -f "$out/linux-x86_64/placewright-player"
            left_out="it could not be copied out of WSL"
        fi
        if [[ -n "$left_out" ]]; then
            echo "fill-runtimes: the Linux player is LEFT OUT: $left_out. The Linux server is kept" >&2
        else
            echo "fill-runtimes: the Linux player is built" >&2
        fi
    else
        echo "fill-runtimes: no $wsl_dir in WSL with src/ and vendor/, so no Linux runtimes" >&2
    fi
fi

if [[ "$web" == 1 ]]; then
    bash scripts/build-web.sh
    rm -rf "$out/web"
    cp -r "$target/web" "$out/web"
fi

echo "fill-runtimes: $out, build $(cat "$out/build")" >&2
find "$out" -maxdepth 2 -type f | sort >&2
