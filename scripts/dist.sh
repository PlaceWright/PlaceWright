#!/usr/bin/env bash
# Builds the programs a game ships with, as fast as the compiler makes them:
#   bash scripts/dist.sh [--no-profile | --profile <file>] [--gpu low|software]
#       [--need-profile] [--offline] [--locked] [--old-systems]
#       [--counting-only | --play-only] [--at-once <n>]
#
# Writes placewright-player and placewright-server to <target>/dist-programs, where
# <target> is CARGO_TARGET_DIR or target. They are built with the `dist` profile of
# Cargo.toml: the whole program optimised as one, which takes several times as long as
# --release. The quick loop is `cargo build --release`.
#
# They are built twice. The first build counts what it runs, scripts/train.py plays the
# fixture places with it, and the second is made for what ran most. That needs, and
# without any of them the programs are built once, with no profile, and it says so:
#   - llvm-profdata, from `rustup component add llvm-tools`
#   - Python 3
#   - a window system and something to draw with; --gpu software draws with none
# --need-profile fails there instead, as a release should.
# --old-systems, on Linux, compiles in an old system's image (linux-build.sh, which needs
# Docker), so that the programs run on old and new distributions alike, as a release's do.
# They are played with here, outside it.
# --no-profile leaves the first build out; --profile takes the counts of an earlier run,
# <target>/train/placewright.profdata, which only fit the source they were made from.
# --counting-only stops after the first build, and --play-only plays with the one that is
# there and leaves its counts for --profile: for linux-build.sh, whose image can build but
# not draw. --at-once plays that many places at the same time (train.py).
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/commit.sh
target="${CARGO_TARGET_DIR:-target}"
mkdir -p "$target"
target="$(cd "$target" && { pwd -W 2>/dev/null || pwd; })"

train=1
need=0
only=""
profile=""
gpu=()
at_once=()
cargo_args=()
cargo=(cargo)
while [[ $# -gt 0 ]]; do
    case "$1" in
        --no-profile) train=0 ;;
        --need-profile) need=1 ;;
        --counting-only) only=counting need=1 ;;
        --play-only) only=play need=1 ;;
        --profile) shift; train=0; profile="${1:?--profile needs a file}" ;;
        --gpu) shift; gpu=(--gpu "${1:?--gpu needs an adapter}") ;;
        --at-once) shift; at_once=(--at-once "${1:?--at-once needs a number}") ;;
        --old-systems) cargo=(bash scripts/linux-build.sh cargo) ;;
        --offline | --locked) cargo_args+=("$1") ;;
        *) echo "dist: unknown option $1" >&2; exit 2 ;;
    esac
    shift
done

host="$(rustc -vV | sed -n 's/^host: //p')"
programs=(-p placewright-player -p placewright-server)
exe=""
flags=()
if [[ "$host" == *windows* ]]; then
    exe=".exe"
    # The C runtime is linked in, so a player needs no Visual C++ runtime installed.
    flags=(-C target-feature=+crt-static)
fi

# build <folder under target> <flag>...: with the target named, so that the flags reach
# the programs and not the build scripts that run here.
build() {
    local folder="$1" all
    shift
    all="$(printf '%s\x1f' "${flags[@]}" "$@")"
    CARGO_ENCODED_RUSTFLAGS="${all%$'\x1f'}" "${cargo[@]}" build --profile dist --target "$host" \
        --target-dir "$target/$folder" "${cargo_args[@]}" "${programs[@]}"
}

if [[ "$train" == 1 ]]; then
    python=""
    for candidate in python3 python py; do
        if "$candidate" -c 'import sys; sys.exit(sys.version_info < (3, 6))' 2>/dev/null; then
            python=$candidate
            break
        fi
    done
    profdata="$(rustc --print sysroot)/lib/rustlib/$host/bin/llvm-profdata$exe"
    without=""
    if [[ ! -f "$profdata" ]]; then
        without="llvm-profdata is missing: rustup component add llvm-tools"
    elif [[ -z "$python" ]]; then
        without="Python 3 is missing"
    else
        if [[ "$only" != play ]]; then
            rm -rf "$target/train"
            mkdir -p "$target/train"
            # With the very settings of the second build: a function's name holds a hash
            # of them, and counts under another name are passed over without a word.
            build dist-counting -C "profile-generate=$target/train"
            [[ "$only" != counting ]] || exit 0
        fi
        counting="$target/dist-counting/$host/dist"
        if "$python" scripts/train.py "$counting/placewright-player$exe" \
            "$counting/placewright-server$exe" "$target/train" "${at_once[@]}" "${gpu[@]}" &&
            "$profdata" merge -o "$target/train/placewright.profdata" "$target"/train/*.profraw; then
            profile="$target/train/placewright.profdata"
            rm -f "$target"/train/*.profraw
        else
            without="the training run failed: its words are above"
        fi
    fi
    [[ -n "$without" ]] && echo "dist: NO PROFILE, so slower programs: $without" >&2
fi
if [[ "$need" == 1 && -z "$profile" ]]; then
    echo "dist: stopped, as --need-profile asks" >&2
    exit 1
fi
[[ "$only" != play ]] || exit 0

used=()
if [[ -n "$profile" ]]; then
    # Whole, as the compiler is run from other folders.
    profile="$(cd "$(dirname "$profile")" && { pwd -W 2>/dev/null || pwd; })/$(basename "$profile")"
    used=(-C "profile-use=$profile")
    # Cargo does not see when the counts change, and would keep what an earlier run's made.
    rm -rf "$target/dist-build"
fi
build dist-build "${used[@]}"
mkdir -p "$target/dist-programs"
for program in placewright-player placewright-server; do
    cp "$target/dist-build/$host/dist/$program$exe" "$target/dist-programs/"
done
echo "dist: $target/dist-programs, $([[ -n "$profile" ]] && echo "made for what runs most" || echo "with no profile")" >&2
