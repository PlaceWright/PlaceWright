#!/usr/bin/env bash
# Builds the Linux programs so that they run on old and new distributions alike. Needs
# Docker.
#
#   bash scripts/linux-build.sh programs <profile> <folder>
#       builds placewright-server and placewright-player with that cargo profile, from
#       the working tree as git would commit it, and puts them in <folder>. On Windows
#       or Linux. The build is kept in the volume placewright-linux, so a second is much
#       quicker; remove it with: docker volume rm placewright-linux
#   bash scripts/linux-build.sh trained <folder>
#       the same two programs as a release ships them, built twice by dist.sh, which plays
#       with the first build in an image of a newer system, with a display with nothing
#       behind it and a driver that draws in software. For release-local.sh
#   VOLUME=<name> names another volume, for two checkouts that build at once
#   bash scripts/linux-build.sh cargo <argument>...
#       runs this machine's own cargo, on Linux, with the folders it uses here, for
#       dist.sh, which also has to run what it builds
#
# A program asks for the C library of the system it was linked on, or a newer one, and
# will not start where it is older. So they are linked in an image of an old system, with
# glibc 2.28: Debian 10, Ubuntu 20.04, RHEL 8 and all that came after. The compilers in it
# are new. scripts/linux-needs.py checks what came out.
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/commit.sh

image=placewright-linux
build_image() {
    docker build --quiet --tag "$image" - >/dev/null <<'DOCKERFILE'
# AlmaLinux 8 with a new GCC, kept up by the Python packagers for this very purpose.
FROM quay.io/pypa/manylinux_2_28_x86_64
# What the player builds with.
RUN dnf install -y alsa-lib-devel systemd-devel rsync && dnf clean all
DOCKERFILE
}
# A system of today for a player to open a window and draw on, with what the release
# workflow's runner has for it: the old image's own driver that draws in software does not
# start.
build_playing_image() {
    local packages
    packages=$(sed -n 's/^ *LINUX_PACKAGES: *"\(.*\)"$/\1/p' .github/workflows/release.yml)
    [[ -n "$packages" ]] || { echo "linux-build: LINUX_PACKAGES is not in release.yml" >&2; exit 1; }
    docker build --quiet --tag "$image-play" --build-arg "PACKAGES=$packages" - >/dev/null <<'DOCKERFILE'
FROM ubuntu:26.04
ARG PACKAGES
RUN apt-get update && apt-get install -y python3 $PACKAGES
DOCKERFILE
}

case "${1:-}" in
programs | trained)
    if [[ "$1" == trained ]]; then
        profile=trained
        out="${2:?trained needs a folder}"
    else
        profile="${2:?programs needs a cargo profile}"
        out="${3:?programs needs a folder}"
    fi
    mkdir -p "$out"
    rm -f "$out/placewright-server" "$out/placewright-player"
    volume="${VOLUME:-$image}"
    build_image
    [[ "$profile" != trained ]] || build_playing_image
    # The tree, through an index of its own so the real one is left alone.
    index=$(mktemp)
    trap 'rm -f "$index"' EXIT
    cp "$(git rev-parse --git-path index)" "$index"
    GIT_INDEX_FILE="$index" git add --all
    tree=$(GIT_INDEX_FILE="$index" git write-tree)
    # Files that have not changed keep their time, so cargo builds only what has. The
    # programs come back on standard output, as a tar.
    git -c core.autocrlf=false -c core.eol=lf archive "$tree" |
        MSYS_NO_PATHCONV=1 docker run --rm --init --interactive --env CARGO_BUILD_JOBS --env PLACEWRIGHT_COMMIT --volume "$volume:/work" "$image" bash -c '
            set -euo pipefail
            exec 3>&1 >&2
            mkdir -p /tmp/tree /work/repo
            tar -x -C /tmp/tree
            rsync -r --links --perms --checksum --delete --exclude /target /tmp/tree/ /work/repo/
            cd /work/repo
            export CARGO_HOME=/work/cargo RUSTUP_HOME=/work/rustup PATH=/work/cargo/bin:$PATH
            command -v rustup >/dev/null ||
                curl -sSfL https://sh.rustup.rs | sh -s -- -y --no-modify-path --profile minimal --default-toolchain none
            rustup show active-toolchain || rustup toolchain install
            if [[ "$1" == trained ]]; then
                rustup component add llvm-tools
                exec bash scripts/dist.sh --counting-only --locked
            fi
            cargo build --locked --profile "$1" -p placewright-server -p placewright-player
            tar -c -C "target/$1" placewright-server placewright-player >&3' linux-build "$profile" |
        if [[ "$profile" == trained ]]; then cat >&2; else tar -x -C "$out"; fi
    if [[ "$profile" == trained ]]; then
        # again <image> <command>: in the folder the first build left.
        again() {
            MSYS_NO_PATHCONV=1 docker run --rm --init --env CARGO_BUILD_JOBS --env PLACEWRIGHT_COMMIT --env CARGO_HOME=/work/cargo \
                --env RUSTUP_HOME=/work/rustup --volume "$volume:/work" --workdir /work/repo "$1" \
                bash -c "set -euo pipefail; PATH=/work/cargo/bin:\$PATH; $2"
        }
        again "$image-play" 'xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" \
            bash scripts/dist.sh --play-only --gpu software --at-once $(($(nproc) / 16 + 1))'
        again "$image" 'bash scripts/dist.sh --profile target/train/placewright.profdata --locked >&2
            tar -c -C target/dist-programs placewright-server placewright-player' | tar -x -C "$out"
    fi
    ;;
cargo)
    shift
    build_image
    rustup="${RUSTUP_HOME:-$HOME/.rustup}"
    cargo="${CARGO_HOME:-$HOME/.cargo}"
    mkdir -p "$cargo/registry"
    exec docker run --rm --init --user "$(id -u):$(id -g)" \
        --volume "$PWD:$PWD" --volume "$rustup:$rustup" --volume "$cargo:$cargo" \
        --workdir "$PWD" --env HOME=/tmp --env "RUSTUP_HOME=$rustup" --env "CARGO_HOME=$cargo" \
        --env CARGO_ENCODED_RUSTFLAGS --env PLACEWRIGHT_COMMIT "$image" "$cargo/bin/cargo" "$@"
    ;;
*)
    echo "linux-build: programs <profile> <folder>, or cargo <argument>..." >&2
    exit 2
    ;;
esac
